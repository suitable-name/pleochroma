//! Showing the picture: what the display cycle carries, when it is due, and the pacing after it.

use super::{
    super::{
        display_thread::{CycleSource, CycleTicket, Delivery, GuideSlices},
        frame_helpers::{FrameActivityFlags, ProgressAfterStop, pacing_sleep},
        local_preview::{self, RenderPhase},
        pacing::{FRAME_PACE, cycle_due},
        trace_state::TraceStamp,
    },
    Flow,
    frame::{Frame, PhaseView, StillSync},
    notes::DISPLAY_FAILURES_TOLD,
    skip,
    state::{LiveLoop, SentCycle},
};
use glam::Vec3;
use std::{
    sync::{Arc, atomic::Ordering},
    thread,
    time::Instant,
};

/// Where the picture of a display cycle is read from.
#[derive(Clone, Copy)]
enum ShownSource {
    /// The ordinary running sum.
    Plain,
    /// An adaptive run's own running sum, of as many samples as its live tiles have, so the
    /// filter weakens as the picture refines.
    Adaptive,
}

/// The picture to show and the sample count its sum is divided by.
#[derive(Clone, Copy)]
struct Shown {
    /// The buffer the picture is read from.
    source: ShownSource,
    /// The samples the sum holds: the display divides by it and the filter's strength follows it.
    count: u32,
}

/// The decisions of one display cycle.
struct Cycle {
    /// The picture to show.
    shown: Shown,
    /// The samples per pixel the progress bar reports against the cap.
    shown_samples: u32,
    /// Whether this is the first iteration reaching the target: it must display exactly once.
    converged_now: bool,
    /// Whether the rate-limited display cycle is due.
    due: bool,
}

impl LiveLoop {
    /// Shows what was traced: the cancel and empty-buffer exits, the GPU status, the display
    /// cycle when it is due, and the pacing. `Continue` says whether a cycle was handed over.
    pub(super) fn present(&mut self, f: &Frame, pv: &PhaseView, st: &StillSync) -> Flow<bool> {
        let inp = &f.inp;
        if inp.cancel.load(Ordering::Acquire) {
            return skip();
        }
        if self.accum.accum_samples == 0 && f.remote.done_now == 0 {
            // The last ranges can all belong to an in-flight remote chunk. Keep the useful
            // preview visible until there is real radiance.
            return self.rest();
        }
        // The picture to show: an adaptive run's own running sum once it has traced a pass; else
        // the ordinary running sum.
        let picture_samples = self.tracer.adaptive_view.picture_samples();
        let shown = if st.adaptive_on && picture_samples > 0 {
            Shown {
                source: ShownSource::Adaptive,
                count: picture_samples,
            }
        } else {
            Shown {
                source: ShownSource::Plain,
                count: self.accum.accum_samples,
            }
        };
        let shown_samples = if st.adaptive_on {
            self.tracer.adaptive_view.samples_shown()
        } else {
            self.accum.accum_samples.saturating_add(f.remote.done_now)
        };
        self.reports
            .gpu_status(self.tracer.gpu_backend.status_message());
        // Denoise on the READBACK path only -- `accum_buffer` stays the raw running sum (never
        // overwritten), so the progressive estimator stays unbiased; only the displayed
        // tone-mapped image is filtered. `denoise_enabled` gates whether that filtering happens
        // at all -- off is a straight tone-map of the raw average.
        //
        // While accumulating, the display cycle is rate-limited with or without the filter
        // (see `next_cycle_at`): tracing is unaffected, but the UI keeps showing the last
        // pushed frame in between (nothing resent, to avoid flickering between filtered and
        // unfiltered). `converged_now`, a reset, a redisplay and a preview always attempt a
        // cycle regardless of the gap.
        let converged_now = !pv.phase.is_preview()
            && if st.adaptive_on {
                self.tracer.adaptive_view.is_finished()
            } else {
                self.accum.accum_samples.saturating_add(f.remote.done_now) >= inp.target_samples
            };
        let always = pv.accumulation_reset()
            || inp.loop_flags.redisplay_requested
            || pv.phase.is_preview()
            || converged_now;
        let due = cycle_due(
            always,
            self.accum.last_cycle_at,
            inp.switches.denoise_enabled,
            Instant::now(),
        );
        let cycle = Cycle {
            shown,
            shown_samples,
            converged_now,
            due,
        };
        let sent = cycle.due && self.send_cycle(f, pv, &cycle);
        // Pacing -- see `FRAME_PACE`: only a moving camera is topped up to the frame interval.
        #[cfg(test)]
        if pv.camera_moving {
            self.paced += 1;
        }
        if let Some(rest) = pacing_sleep(pv.camera_moving, f.started.elapsed(), FRAME_PACE) {
            thread::sleep(rest);
        }
        Flow::Continue(sent)
    }

    /// Hands the picture to the display thread, which denoises, tone-maps and pushes it.
    ///
    /// The render thread never blocks on a display cycle's cost -- it hands the frame off and
    /// keeps tracing. At most one cycle may be in flight, so a cycle is skipped (not queued)
    /// while the previous one runs; the next iteration retries. Exception: `converged_now` must
    /// always display exactly once, so that send waits out any in-flight cycle instead of
    /// skipping. Returns whether a cycle was handed over.
    fn send_cycle(&mut self, f: &Frame, pv: &PhaseView, cycle: &Cycle) -> bool {
        let inp = &f.inp;
        let can_send = if cycle.converged_now || pv.phase == RenderPhase::Bootstrap {
            // Bounded, not an unconditional spin -- a display thread that has stopped finishing
            // cycles (e.g. it died mid-panic) must not hang this loop forever; give up on THIS
            // cycle instead.
            self.display.wait_until_ready(&inp.cancel)
        } else {
            !self.display.busy()
        };
        if !can_send {
            return false;
        }
        let (metrics_version, evaluated) = self.reports.metrics_worker.latest();
        let stamp = TraceStamp::next();
        let mut work = self.display.reclaim();
        let (accum, adaptive) = (&self.accum, &self.tracer.adaptive_view);
        let source = cycle.shown.source;
        // The picture is built here, straight into the cycle's buffer, and only when it is sent.
        let write_sum = |out: &mut Vec<Vec3>| match source {
            ShownSource::Plain => out.extend_from_slice(&accum.accum_buffer),
            ShownSource::Adaptive => adaptive.write_sum(out),
        };
        let guides = local_preview::denoise_this_cycle(
            inp.switches.denoise_enabled,
            pv.phase,
            accum.accum_samples,
        )
        .then_some(GuideSlices {
            depth: &accum.first_hit_depth,
            normal: &accum.first_hit_normal,
            facet_id: &accum.first_hit_facet_id,
            path_sig: &accum.first_hit_path_sig,
        });
        work.fill(
            CycleTicket {
                generation: self.display.current_generation(),
                scene_generation: inp.scene_generation,
                cancel: Arc::clone(&inp.cancel),
            },
            &CycleSource {
                size: (pv.width, pv.height),
                samples: cycle.shown.count,
                sum: &write_sum,
                guides,
            },
            evaluated,
            // `push_frame_to_ui`'s own activity start/finish reads these straight off this
            // cycle's already-computed `camera_moving`/`converged_now` -- see
            // `frame_helpers::FrameActivityFlags`'s own doc comment.
            FrameActivityFlags {
                phase: pv.phase,
                camera_moving: pv.camera_moving,
                converged: cycle.converged_now,
                samples: if pv.phase.is_preview() {
                    0
                } else {
                    cycle.shown_samples
                },
                target_samples: inp.target_samples,
                stamp,
            },
        );
        // Fold the epoch's remote contribution (finished chunks plus the in-flight one) into
        // THIS cycle's pooled copy only -- never into `accum_buffer` itself, and with no second
        // full-frame copy: the sum is added straight into the buffer `fill` just wrote. This
        // read-lock-and-add happens at the display cadence, not the hot per-sample trace path.
        // The count comes from the SAME locked read as the radiance, so the tone mapper's
        // divisor always matches the sum.
        if let Some(epoch) = f.remote.epoch.as_ref() {
            // Records what THIS cycle actually displayed, so the "local converged" check knows
            // remote has nothing new the next time it reads a bigger count.
            self.accum.last_displayed_remote_samples =
                work.add_remote(|dst| epoch.add_remote_into(dst));
        }
        self.display.send(work);
        // The books of this cycle are written when it answers, see `settle_display`.
        self.reports.sent = Some(SentCycle {
            stamp,
            converged: cycle.converged_now,
        });
        // The cycle of a picture still being traced starts the activity on the UI side.
        if !cycle.converged_now {
            self.reports.trace_running = true;
        }
        self.accum.publication_pending = false;
        if pv.phase.is_preview() {
            self.preview.published();
        }
        self.reports.pushed_metrics_version = metrics_version;
        self.accum.last_cycle_at = Some(Instant::now());
        true
    }

    /// Books what became of the newest display cycle; answers for older ones are ignored.
    pub(super) fn settle_display(&mut self) {
        let answers: Vec<_> = self.display.settled().collect();
        for (stamp, delivery) in answers {
            let Some(sent) = self.reports.sent.take_if(|sent| sent.stamp == stamp) else {
                continue;
            };
            match delivery {
                Delivery::Shown => {
                    self.reports.display_failures = 0;
                    if sent.converged && self.reports.announced < sent.stamp {
                        self.reports.trace_running = false;
                    }
                }
                Delivery::Withdrawn => {
                    self.forget_pushed_figures();
                    self.show_again();
                }
                Delivery::Failed => {
                    self.forget_pushed_figures();
                    self.reports.display_failures =
                        self.reports.display_failures.saturating_add(1);
                    if self.reports.display_failures < DISPLAY_FAILURES_TOLD {
                        self.show_again();
                    } else if sent.converged {
                        // Nothing renders any more, so the activity would stay beside the
                        // refusal.
                        self.reports.trace_stopped(ProgressAfterStop::Clear);
                    }
                }
            }
        }
    }

    /// Has the picture sent again, also by the parked path of a combined image.
    const fn show_again(&mut self) {
        self.accum.publication_pending = true;
        self.accum.last_displayed_remote_samples = 0;
    }

    /// The window may not have the figures of a picture it did not show: they go out again.
    const fn forget_pushed_figures(&mut self) {
        self.reports.pushed_metrics_version = 0;
    }
}
