//! The plan worker thread of the solid preview.
//!
//! It holds [`build_planned_frame`], the only caller of the multi-second
//! `live_update::plan_preview_limited`, and the [`super::SolidPreviewState`] methods that spawn and
//! feed this thread. See the parent module for why it is separate from the render worker.
//!
//! The planner is `pleochroma_solid::preview::build_planned_frame`, shared with the web app.
//! [`build_planned_frame`] here adds the desktop's theme.

use super::{
    RedrawGate, SolidPreviewState,
    controller::{FindingsCheck, PlanPanel, SharedPanels},
    health::{self, PictureFailure},
    picture::{Verdict, verdict},
    request::{PlanJob, PlannedFrame, RedrawRequest, StampedPlan},
    sink::LateFindings,
};
use crate::{
    bridge::render_thread::EnqueueError,
    gui::{
        background::guarded,
        editor::{PanelLook, SolvedPanel, ToolCheck},
        thread_start::{refusal_sentence, start_view_worker},
    },
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{Design, ManufacturabilityWarning};
use std::sync::{
    Arc, PoisonError,
    atomic::Ordering,
    mpsc::{self, Sender},
};

/// How many planned designs' panels [`store_panel`] keeps: the one being drawn, the one the
/// plan worker finished since, and a little slack. Older ones can never be asked for again
/// (the render worker only ever looks up a frame it has just been handed).
const KEPT_PANELS: usize = 4;

/// Whether a plan deserves a panel, and with it the manufacturability pass, at all.
///
/// Not a plan whose frame is held over (its stone is not the finished solve, and no second
/// plan follows it: the next edit brings the pass). Not an unsolvable plan (it carries
/// no masts), and not a Slice-tool provisional plan: the sink never shows a provisional
/// frame's findings (`gui::solid_sink` files rows for committed frames only), so the pass would
/// only delay the next plan.
#[must_use]
const fn findings_wanted(generation: u64, stale: bool, unsolvable: bool) -> bool {
    !stale && !unsolvable && crate::gui::editor::frame_updates_mast_cache(generation)
}

/// Whether a plan that will run its own pass is already queued behind the plan that just
/// finished, `queued` being the generation of the job waiting in the plan gate, if any.
///
/// A provisional plan (a Slice-tool drag) does not count: it owes no pass, and nothing else
/// would badge the committed design's rows. The sink replaces the rows of a plan a newer one
/// has overtaken anyway, so the finished plan's pass would be work for rows nobody sees.
#[must_use]
pub(super) fn newer_plan_will_run_a_pass(queued: Option<u64>) -> bool {
    queued.is_some_and(crate::gui::editor::frame_updates_mast_cache)
}

/// What the panel of one finished plan is built from. See [`panel_job`].
pub(super) struct PanelJob {
    design: Arc<Design>,
    masts: Vec<SolvedTier>,
    look: PanelLook,
}

/// The panel a finished plan is owed, or `None` when the plan asked for none (no `look`), when
/// it is owed none ([`findings_wanted`]) or when its masts do not describe its design: a list
/// of another length (left over from before a tier was added or removed) would badge the
/// wrong rows.
pub(super) fn panel_job(
    generation: u64,
    design: &Arc<Design>,
    solved: Option<&[SolvedTier]>,
    stale: bool,
    unsolvable: bool,
    look: Option<&PanelLook>,
) -> Option<PanelJob> {
    let look = look?;
    if !findings_wanted(generation, stale, unsolvable) {
        return None;
    }
    let masts = solved.filter(|masts| masts.len() == design.tiers.len())?;
    Some(PanelJob {
        design: Arc::clone(design),
        masts: masts.to_vec(),
        look: look.clone(),
    })
}

/// The panel of `job`, or `None` when a newer plan of the design waits, already or while the
/// panel is being built: its rows would be replaced at once, and the plan nothing waits behind
/// brings its own.
pub(super) fn panel_of(
    job: &PanelJob,
    plan_gate: &RedrawGate<StampedPlan>,
) -> Option<SolvedPanel> {
    let overtaken =
        || newer_plan_will_run_a_pass(plan_gate.peek(|queued| queued.job.generation));
    build_panel(job, |job| {
        SolvedPanel::of(
            &job.design,
            &job.masts,
            &job.look,
            ToolCheck::Later,
            &overtaken,
        )
    })
}

/// Runs `build` for `job`. A panic costs the panel and not the picture.
pub(super) fn build_panel(
    job: &PanelJob,
    build: impl FnOnce(&PanelJob) -> Option<SolvedPanel>,
) -> Option<SolvedPanel> {
    guarded("The panel of a plan", || build(job))
        .ok()
        .flatten()
}

/// The manufacturability pass owed for one finished plan of a design with concave tools: the
/// full pass over `design` and its masts, which the plan worker runs AFTER it has handed the
/// plan's frame on (check 6 builds a solid per concave tool, and a frame must not wait for
/// that). See [`findings_job`].
pub(super) struct FindingsJob {
    generation: u64,
    design: Arc<Design>,
    masts: Vec<SolvedTier>,
}

impl FindingsJob {
    /// The pass itself: the same one the inline UI code would run, but off the UI thread.
    /// `stopped` is asked before each solid; `None` when it said yes.
    pub(super) fn run(&self, stopped: &dyn Fn() -> bool) -> Option<Vec<ManufacturabilityWarning>> {
        pleochroma_editor::view_model::rows::solved_manufacturability_warnings_until(
            &self.design,
            &self.masts,
            stopped,
        )
    }
}

/// The pass a finished plan is owed after its frame: that of a plan that is owed a panel
/// ([`panel_job`]) and whose design has concave tiers. The findings of every other design
/// travel in the panel.
pub(super) fn findings_job(
    generation: u64,
    design: &Arc<Design>,
    solved: Option<&[SolvedTier]>,
    stale: bool,
    unsolvable: bool,
    look: Option<&PanelLook>,
) -> Option<FindingsJob> {
    let PanelJob { design, masts, .. } =
        panel_job(generation, design, solved, stale, unsolvable, look)
            .filter(|job| !job.design.concave_tiers.is_empty())?;
    Some(FindingsJob {
        generation,
        design,
        masts,
    })
}

/// What a finished frame owes: the panel to build before it goes on and the pass to run after.
fn owed_for(
    frame: &PlannedFrame,
    look: Option<&PanelLook>,
) -> (Option<PanelJob>, Option<FindingsJob>) {
    let solved = frame.solved.as_deref();
    let unsolvable = frame.unsolvable_status.is_some();
    (
        panel_job(
            frame.generation,
            &frame.design,
            solved,
            frame.held_over,
            unsolvable,
            look,
        ),
        findings_job(
            frame.generation,
            &frame.design,
            solved,
            frame.held_over,
            unsolvable,
            look,
        ),
    )
}

/// Runs the pass `owed` to the plan the worker has just handed on, unless a plan with a pass of
/// its own is already waiting in `plan_gate`.
///
/// The pass runs on the plan worker, so every plan behind it waits for it. During a drag the
/// next plan is nearly always queued by the time the previous one is done, and its frame is the
/// one the cutter looks at: the pass of the plan it replaces would badge rows that are about to
/// be replaced. Skipping it keeps the drag as quick as the solves alone; the findings of the
/// newest plan, the one nothing queues behind, still arrive.
pub(super) fn finish_findings(
    state: &SolidPreviewState,
    plan_gate: &RedrawGate<StampedPlan>,
    owed: Option<FindingsJob>,
) {
    let Some(job) = owed else {
        return;
    };
    let overtaken =
        || newer_plan_will_run_a_pass(plan_gate.peek(|queued| queued.job.generation));
    if overtaken() {
        return;
    }
    deliver_findings(state, job, &*state.work.check, &overtaken);
}

/// Runs `job` and delivers its findings to the sink as the follow-up update to the frame the
/// plan worker submitted before. A plan that comes meanwhile ends the pass before its next
/// solid. A panic costs the findings (the rows keep what their frame showed), never the
/// thread.
fn deliver_findings(
    state: &SolidPreviewState,
    job: FindingsJob,
    check: &FindingsCheck,
    stopped: &dyn Fn() -> bool,
) {
    let Ok(Some(findings)) = guarded("The manufacturability check", || check(&job, stopped)) else {
        return;
    };
    state.sink.apply_findings(LateFindings {
        generation: job.generation,
        design: job.design,
        masts: job.masts,
        warnings: Arc::new(findings),
    });
}

/// Files `panel` as the panel of `design`, dropping the oldest entries past [`KEPT_PANELS`].
pub(super) fn store_panel(slot: &SharedPanels, design: &Arc<Design>, panel: Box<SolvedPanel>) {
    let mut kept = slot.lock().unwrap_or_else(PoisonError::into_inner);
    kept.push(PlanPanel {
        design: Arc::clone(design),
        panel,
    });
    let surplus = kept.len().saturating_sub(KEPT_PANELS);
    kept.drain(..surplus);
}

/// Takes out the panel [`store_panel`] filed for exactly this `design` allocation, if the plan
/// worker built (and has not yet forgotten) one.
pub(super) fn take_panel(slot: &SharedPanels, design: &Arc<Design>) -> Option<Box<SolvedPanel>> {
    let mut kept = slot.lock().unwrap_or_else(PoisonError::into_inner);
    let place = kept
        .iter()
        .rposition(|entry| Arc::ptr_eq(&entry.design, design))?;
    Some(kept.remove(place).panel)
}

/// `pleochroma_solid::preview::build_planned_frame` with this desktop's theme: runs
/// `live_update::plan_preview_limited` (the expensive, potentially multi-second call) and builds
/// the facet-level style from its result.
pub fn build_planned_frame(job: PlanJob) -> PlannedFrame {
    // The theme read when the worker picks the job up.
    pleochroma_solid::preview::build_planned_frame_themed(job, draws_high_contrast())
}

/// Whether the live Solid view is drawn with `SolidStyle::high_contrast()` now, for the plan
/// worker and for the render worker, which also draws stones that were never planned.
///
/// Unit tests draw in parallel with the preferences tests, which switch the process-wide flag;
/// the pixel pins must never see it.
pub(super) fn draws_high_contrast() -> bool {
    !cfg!(test) && crate::gui::preferences::high_contrast_flag()
}

impl SolidPreviewState {
    /// The PLAN worker's counterpart of [`super::SolidPreviewState::submit`]: lazily spawns
    /// the worker, then pushes `job` through `self.plan_gate` and wakes it if this call won
    /// the race. A burst of edits collapses to the running solve plus the latest queued one.
    pub(super) fn submit_plan(&self, job: StampedPlan) {
        let tx = {
            let mut guard = self
                .plan_wake
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(tx) = guard.as_ref() {
                tx.clone()
            } else {
                match self.spawn_plan_worker() {
                    Ok(tx) => {
                        *guard = Some(tx.clone());
                        tx
                    }
                    // Nothing is kept, so the next edit starts the worker again.
                    Err(error) => {
                        drop(guard);
                        let what = "The design could not be solved for the picture";
                        self.sink.refused(refusal_sentence(what, &error));
                        return;
                    }
                }
            }
        };
        self.plan_gate
            .post(job, || tx.send(()).map_err(|_| EnqueueError::Closed));
    }

    /// Spawns the PLAN worker thread. Called at most once, guarded by `plan_wake`. This is the
    /// only thread that calls [`build_planned_frame`], so render requests never wait on a solve.
    ///
    /// Each finished [`PlannedFrame`] goes to the RENDER worker through
    /// [`super::SolidPreviewState::submit`], reached via `self_weak`.
    fn spawn_plan_worker(&self) -> std::io::Result<Sender<()>> {
        let (tx, rx) = mpsc::channel::<()>();
        let plan_gate = Arc::clone(&self.plan_gate);
        let generation_floor = Arc::clone(&self.generation_floor);
        let picture = Arc::clone(&self.picture);
        let newest_plan = Arc::clone(&self.newest_plan);
        let panels = Arc::clone(&self.panels);
        let sink = Arc::clone(&self.sink);
        let health = Arc::clone(&self.health);
        let work = self.work.clone();
        let self_weak = self
            .self_weak
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        start_view_worker("solid-plan", move || {
            for () in rx {
                #[cfg(feature = "ui-harness")]
                let _work = crate::harness_support::view_work::ViewWork::planning();
                // Same "may be newer than the request that woke us" coalescing
                // [`super::render`]'s own worker loop relies on -- a burst of edits
                // against a slow design collapses to the latest one queued behind
                // whichever solve is currently running.
                let Some(StampedPlan { token, job, look }) = plan_gate.take() else {
                    continue;
                };
                // a `PlanJob` queued (or already in flight) for a design
                // `reset_for_new_design` has since replaced must not be solved
                // and handed back as a frame -- `Self::bump_generation_floor`
                // moves this floor past every generation the OLD design could
                // still have queued the moment New/Load/Open replaces it.
                let current_picture = || *picture.lock().unwrap_or_else(PoisonError::into_inner);
                if job.generation < generation_floor.load(Ordering::Relaxed)
                    || verdict(token, current_picture()) == Verdict::Drop
                {
                    #[cfg(feature = "ui-harness")]
                    crate::harness_support::record_frame_event(
                        crate::harness_support::FrameEvent::PlanDroppedByFloor,
                    );
                    continue;
                }
                // A panic inside the planner must cost this one replan, not the thread:
                // a dead plan worker silently ignores every later edit and Cut slider
                // move, so the view freezes on its last frame until a restart.
                let failure = PictureFailure {
                    token,
                    generation: job.generation,
                };
                let plan = &work.plan;
                let Ok(frame) = guarded("The preview's plan", || plan(job)) else {
                    // A newer request on its way says what its picture shows itself.
                    if verdict(token, current_picture()) == Verdict::Show
                        && !super::render::plan_is_refused(
                            failure.generation,
                            generation_floor.load(Ordering::Relaxed),
                            newest_plan.load(Ordering::Relaxed),
                        )
                    {
                        health::report(&health, &*sink, failure);
                    }
                    continue;
                };
                // The solve took seconds: a design replaced (New/Load) or a newer plan asked
                // for meanwhile makes this frame stale, and it is not handed on. The same
                // check runs again before the render worker draws it.
                if verdict(token, current_picture()) == Verdict::Drop
                    || super::render::plan_is_refused(
                        frame.generation,
                        generation_floor.load(Ordering::Relaxed),
                        newest_plan.load(Ordering::Relaxed),
                    )
                {
                    #[cfg(feature = "ui-harness")]
                    crate::harness_support::record_frame_event(
                        crate::harness_support::FrameEvent::PlanDroppedByFloor,
                    );
                    continue;
                }
                // The panel is built HERE, before the frame moves on, so that picture and
                // table change together and the UI thread only assigns it. The check of
                // concave tools carves every tool out of the solid, which is no work to put
                // in front of the picture: the frame goes first and those findings follow as
                // their own update. A Slice-tool provisional plan owes neither.
                let (panel, owed) = owed_for(&frame, look.as_ref());
                if let Some(state) = self_weak.upgrade() {
                    if let Some(job) = &panel
                        && let Some(built) = panel_of(job, &plan_gate)
                    {
                        store_panel(&panels, &job.design, Box::new(built));
                    }
                    state.submit(RedrawRequest::Planned(Box::new(frame)), token);
                    finish_findings(&state, &plan_gate, owed);
                }
            }
        })?;
        Ok(tx)
    }
}
