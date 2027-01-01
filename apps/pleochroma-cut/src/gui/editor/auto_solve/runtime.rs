//! The UI-thread-confined `Runtime` singleton auto-solve's other submodules share,
//! plus the handles [`init`] stashes into it for later retrieval.

use crate::{
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            activity::ActivityRegistry,
            callbacks::adoption_notice::PendingAdoption,
            state::EditorState,
            view::{PanelLook, SolidLastSolved, SolvedFields},
        },
        latest_worker::LatestWorker,
        long_jobs::JobTicket,
        solid_preview::preview_state::SolidPreviewState,
    },
};
use super::{carry::SameStone, dispatch::SolveRequest, run::Running};
use pleochroma_cut_core::Design;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// The number of the newest dispatch; counts over the windows, so a late result of a closed
/// one never matches.
static LAST_SOLVE: AtomicU64 = AtomicU64::new(0);

/// The number of a new dispatch, above every number given out before.
pub(super) fn next_seq() -> u64 {
    LAST_SOLVE.fetch_add(1, Ordering::Relaxed) + 1
}

/// The state of the solve wiring of one window; see the parent module doc comment.
#[derive(Default)]
pub(super) struct Runtime {
    /// Set by [`init`]. Lets a completed background solve push into the shared solid
    /// preview.
    pub(super) preview_state: Option<Arc<SolidPreviewState>>,
    pub(super) solid_last_solved: Option<SolidLastSolved>,
    /// Set by [`init`].
    pub(super) render_ctx: Option<Arc<Mutex<RenderContext>>>,
    /// Set by [`stash_editor_state`]. A `Send` completion closure cannot capture the
    /// `Rc`, so it reads the state through [`editor_state`] on the UI thread.
    pub(super) editor_state: Option<Rc<RefCell<EditorState>>>,
    /// Set by [`init`]. The status strip's list, which the long jobs put their chips on.
    pub(super) activity: Option<Rc<ActivityRegistry>>,
    /// The one solve worker, made by the first dispatch. Only the newest request counts: a
    /// new one, and `cancel`, raise the flag of the one that runs.
    pub(super) worker: Option<LatestWorker<SolveRequest>>,
    /// The background solve the window waits for (see `run`).
    pub(super) running: Option<Running>,
    /// The job of the running Solve, with its chip: there from the dispatch to `run::end`.
    pub(super) ticket: Option<JobTicket>,
    /// What is remembered of the design that is open.
    pub(super) of_design: OfDesign,
}

/// What the solve wiring remembers of the design that is open. A new design starts with a new one.
#[derive(Default)]
pub(super) struct OfDesign {
    /// The most recent measured solve wall time for this design -- `None` until the first
    /// solve since the last New/Load. Drives `scheduling::should_schedule_auto_solve`.
    pub(super) last_solve: Option<Duration>,
    /// The debounce timer auto-solve restarts on every eligible edit. Replacing this
    /// with a fresh `Timer` cancels whatever the previous one had pending -- Slint
    /// stops a `Timer`'s callback from firing once the `Timer` itself is dropped.
    pub(super) debounce: Option<slint::Timer>,
    /// The design snapshot [`super::replan::stash_current_design`] last
    /// recorded, paired with the generation it was cloned at -- see that function's
    /// own doc comment. Read by [`super::replan::take_matching_design`] once a
    /// solid-preview frame lands claiming the SAME generation, so the tier table can
    /// be rebuilt from its already-solved masts instead of triggering a second,
    /// redundant `Design::solve()`.
    ///
    /// Shared as an `Arc<Design>`: `view::submit_preview_replan_for` makes one snapshot per
    /// edit-intent frame and stores a cheap `Arc::clone` here. See that function for the
    /// remaining deep clone, the solid-preview worker's `ReplanRequest::design`.
    pub(super) current_design: Option<(u64, Arc<Design>)>,
    /// The design [`super::replan::take_matching_design`] last took, with its generation: the
    /// frame that took the stash files its masts in the shared cache right after, and names
    /// the design they were solved for ([`super::replan::design_of_generation`]).
    pub(super) taken_design: Option<(u64, Arc<Design>)>,
    /// `true` while the design's over-`MAX_PLANES` warning toast is already shown.
    /// Stops a design stuck over the cap from toasting on every edit. Reset when a
    /// result comes back under the cap.
    pub(super) too_many_planes_toasted: bool,
    /// `true` from [`super::reset_for_new_design`] until the first plane claim of the new
    /// design has framed the stone. Later results of the same design do not re-frame.
    pub(super) frame_pending: bool,
    /// The generations that are the same stone as the newest one (see `carry`).
    pub(super) same_stone: SameStone,
    /// The generations that have the masts of the newest one (see `carry`).
    pub(super) same_masts: SameStone,
    /// The panel on screen; `None` when the rows show no solve.
    pub(super) panel_on_screen: Option<PanelOnScreen>,
    /// The Adopt notice waiting for the solve its refresh runs, so the
    /// displacement figures come from that one solve instead of a second one. Cleared when a
    /// different design replaces this one.
    pub(super) pending_adoption: Option<PendingAdoption>,
    /// The fields of the last solve on screen, with its generation, for a refresh of the same
    /// masts (see [`solved_fields_of_masts`]).
    pub(super) solved_fields: Option<(u64, Arc<SolvedFields>)>,
}

/// The panel on screen: whose solve it shows, the materials it was made with, and whether the
/// rows show the findings.
pub(super) struct PanelOnScreen {
    generation: u64,
    look: PanelLook,
    findings: bool,
}

impl Runtime {
    /// Whether the setup of a window has put one of its handles here. The solve, the debounce
    /// and what is remembered of the design do not count: the running window fills them again.
    pub(super) const fn keeps_the_window(&self) -> bool {
        self.preview_state.is_some()
            || self.solid_last_solved.is_some()
            || self.render_ctx.is_some()
            || self.editor_state.is_some()
            || self.activity.is_some()
    }
}

crate::gui::window_local::window_local! {
    /// The solve of this window.
    pub(super) static RUNTIME: Runtime, holds: Runtime::keeps_the_window;
}

/// Forgets what was remembered of the design before. The notice of an Adopt on it has nothing
/// left to describe.
pub(super) fn start_design(rt: &mut Runtime) {
    rt.of_design = OfDesign {
        frame_pending: true,
        ..OfDesign::default()
    };
}

/// Stashes the shared handles this module needs. Called once from
/// `setup_editor_callbacks`, before any dispatch can happen.
///
/// The value of a window set up before on this thread is dropped, and with it its worker.
pub(in crate::gui::editor) fn init(
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    render_ctx: &Arc<Mutex<RenderContext>>,
    activity: &Rc<ActivityRegistry>,
) {
    RUNTIME.set(Runtime {
        preview_state: Some(Arc::clone(preview_state)),
        solid_last_solved: Some(Arc::clone(solid_last_solved)),
        render_ctx: Some(Arc::clone(render_ctx)),
        activity: Some(Rc::clone(activity)),
        ..Runtime::default()
    });
}

/// Returns the shared solid-preview handle that [`init`] stashed, if any. Lets the tier
/// callbacks resubmit the facet overlay without an extra parameter.
pub(in crate::gui::editor) fn preview_state() -> Option<Arc<SolidPreviewState>> {
    RUNTIME.with(|rt| rt.preview_state.clone())
}

/// Returns the shared "last solved" cache [`init`] stashed, if it has run yet --
/// same reasoning as [`preview_state`], for the callbacks that need to build a
/// `facet_map::FacetMap` against the last rendered frame's masts without a new
/// parameter on their own fixed call sites.
pub(in crate::gui::editor) fn solid_last_solved() -> Option<SolidLastSolved> {
    RUNTIME.with(|rt| rt.solid_last_solved.clone())
}

/// Returns the shared [`ActivityRegistry`] [`init`] stashed, if it has run yet --
/// same reasoning as [`preview_state`]/[`solid_last_solved`], so
/// `callbacks::solve_actions`'s Deep Solve/Optimize dispatch and completion
/// handlers can register/finish their own activities without a new parameter on
/// their own fixed call sites. `None` only if this is called before
/// [`setup_editor_callbacks`](super::super::setup_editor_callbacks) has run `init`,
/// which cannot happen from any real Slint callback.
#[must_use]
pub(in crate::gui) fn activity() -> Option<Rc<ActivityRegistry>> {
    RUNTIME.with(|rt| rt.activity.clone())
}

/// Stashes the editor state handle for [`editor_state`] below -- called from
/// `callbacks::solve_actions::setup_deep_solve_callback`, which already holds the
/// `Rc` and runs once on the UI thread before the event loop starts.
pub(in crate::gui::editor) fn stash_editor_state(state: &Rc<RefCell<EditorState>>) {
    RUNTIME.with_mut(|rt| rt.editor_state = Some(Rc::clone(state)));
}

/// Returns the editor state handle [`stash_editor_state`] stashed, if it has run
/// yet. Used by completion closures that must be `Send` and therefore cannot
/// capture the `Rc` themselves; they run on the UI thread, where this is valid.
#[must_use]
pub(in crate::gui::editor) fn editor_state() -> Option<Rc<RefCell<EditorState>>> {
    RUNTIME.with(|rt| rt.editor_state.clone())
}

/// Arms the Adopt notice that the next solve of the adopted design delivers. Returns the notice
/// it displaces, if one was still waiting, so the caller can settle it.
pub(in crate::gui::editor) fn arm_pending_adoption(
    pending: PendingAdoption,
) -> Option<PendingAdoption> {
    RUNTIME.with_mut(|rt| rt.of_design.pending_adoption.replace(pending))
}

/// Takes the armed Adopt notice, if any.
pub(in crate::gui::editor) fn take_pending_adoption() -> Option<PendingAdoption> {
    RUNTIME.with_mut(|rt| rt.of_design.pending_adoption.take())
}

/// Keeps `fields`, built by the solve of `generation`, for the frame that shows the same solve.
pub(in crate::gui::editor) fn file_solved_fields(generation: u64, fields: Arc<SolvedFields>) {
    RUNTIME.with_mut(|rt| rt.of_design.solved_fields = Some((generation, fields)));
}

/// The kept fields when they belong to the stone of `generation` (see `carry`).
#[cfg(test)]
#[must_use]
pub(in crate::gui::editor) fn solved_fields_of(generation: u64) -> Option<Arc<SolvedFields>> {
    RUNTIME.with(|rt| {
        let same_stone = rt.of_design.same_stone;
        let wanted = same_stone.now(generation);
        rt.of_design
            .solved_fields
            .as_ref()
            .filter(|(held, _)| same_stone.now(*held) == wanted)
            .map(|(_, fields)| Arc::clone(fields))
    })
}

/// The kept fields when they were read off the masts of `generation`, whatever the look.
#[must_use]
pub(in crate::gui::editor) fn solved_fields_of_masts(generation: u64) -> Option<Arc<SolvedFields>> {
    RUNTIME.with(|rt| {
        let same_masts = rt.of_design.same_masts;
        let wanted = same_masts.now(generation);
        rt.of_design
            .solved_fields
            .as_ref()
            .filter(|(held, _)| same_masts.now(*held) == wanted)
            .map(|(_, fields)| Arc::clone(fields))
    })
}

/// Remembers the panel that was just put on screen.
pub(in crate::gui::editor) fn note_panel(generation: u64, look: PanelLook, findings: bool) {
    RUNTIME.with_mut(|rt| {
        rt.of_design.panel_on_screen = Some(PanelOnScreen {
            generation,
            look,
            findings,
        });
    });
}

/// The rows of the panel of `generation` now show the findings. The look of the panel stays the
/// one it was made with: the findings change the rows, not the weight.
pub(in crate::gui::editor) fn note_late_findings(generation: u64) {
    RUNTIME.with_mut(|rt| {
        let same_stone = rt.of_design.same_stone;
        if let Some(panel) = &mut rt.of_design.panel_on_screen
            && same_stone.now(panel.generation) == same_stone.now(generation)
        {
            panel.findings = true;
        }
    });
}

/// The rows show no solve any more.
pub(in crate::gui::editor) fn forget_panel() {
    RUNTIME.with_mut(|rt| rt.of_design.panel_on_screen = None);
}

/// Whether the panel on screen is the whole one of `generation` in the look `look`: nothing is
/// left to work out for it.
#[must_use]
pub(in crate::gui::editor) fn panel_is_whole(generation: u64, look: &PanelLook) -> bool {
    RUNTIME.with(|rt| {
        let same_stone = rt.of_design.same_stone;
        rt.of_design.panel_on_screen.as_ref().is_some_and(|panel| {
            panel.findings
                && panel.look.is(look)
                && same_stone.now(panel.generation) == same_stone.now(generation)
        })
    })
}

/// Returns the shared [`RenderContext`] handle [`init`] stashed, if
/// it has run yet -- lets `callbacks::tier_actions`'s Solid-view hover/click
/// callbacks read the configured render resolution without
/// a new parameter on their own fixed call sites in
/// `gui::editor::mod`, which this module does not own.
pub(in crate::gui::editor) fn render_ctx() -> Option<Arc<Mutex<RenderContext>>> {
    RUNTIME.with(|rt| rt.render_ctx.clone())
}
