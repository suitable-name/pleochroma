//! The finished stone, for everything that must not follow the Cut slider.
//!
//! The Cut slider draws the open design cut back to some step: the Solid view, the Live
//! Render picture and the live remote dispatch all follow it, on purpose, so a cutter can
//! see the stone after every tier. A file that leaves the program is a different matter: the
//! high-resolution export, the tilt video (and the tilt curves printed on it) and a remote
//! final render must show the FINISHED gem whatever the slider says, or a half-cut stone
//! would be delivered by accident.
//!
//! Those paths capture their scene from the render context, which holds whatever the
//! viewport shows. They ask for the finished stone first ([`finished_stone_then`], or
//! [`finished_stone_job`] from a worker thread): it is `Some` only when the editor owns the
//! viewport and the slider has the design cut back, and then holds the whole design's planes
//! and concave tools, to be swapped into the capture (`SceneSnapshot::capture_finished`).
//! With the slider at Finished, or with a Library row on the viewport, it is `None` and the
//! capture is the render context as it stands.
//!
//! # Never solves on the UI thread
//!
//! The whole stone needs the design's masts, and `Design::solve` takes seconds for a large
//! design. The UI thread therefore only ever reads them from the editor's solve cache, and
//! only when the cache was stored for exactly the design's current generation (the tier
//! count alone is not enough: an angle nudge keeps it). When it has nothing current:
//!
//! - [`finished_stone_then`] hands the solve to the editor's solve worker and runs its
//!   continuation when the result lands;
//! - [`FinishedStoneJob::resolve`] solves on the calling thread, for a caller that is
//!   already a worker (the tilt hover preview).
//!
//! Either way the masts are stored back in the cache under the generation they describe. The
//! hover worker serves one request at a time and files its masts, so a pointer sweeping the
//! tilt curve costs at most one finished solve per edit, not one per event, and a solve
//! nobody wants any more is stopped.
//!
//! # Never delivers a wrong stone
//!
//! A stone is delivered only for the design it was built from. The result of
//! [`finished_stone_then`] is a [`Finished`]: when the design does not solve, the editor
//! moved on while the solve ran, the solve was displaced by a newer request or could not
//! start, or its window was closed, it is the `Err` side, a [`Withheld`], and the caller must
//! not export: the exports and the render queue refuse with a sentence for its own reason,
//! the tilt curves draw nothing, and the hover preview shows the reason in its status line.
//! It is never the render context's half-cut stone in disguise.
//!
//! The decisions are pure functions; only the two entry points touch the window, the render
//! context and the editor state.

use super::{
    auto_solve::{editor_state, solid_last_solved},
    native_io::{SolveFailure, resolve_solve_at},
    state::EditorState,
};
use crate::{
    MainWindow, SolidPreviewModel, ViewportModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::solid_preview::{
        cut_slider,
        preview_state::{LastSolved, SolidLastSolved},
    },
    gui::view_modes::EditViewMode,
    gui::window_local::window_local,
};
use pleochroma::geometry::meet_solver::{SolveControl, SolvedTier};
use pleochroma_cut_core::Design;
use pleochroma_solid::preview::StoneGeometryBuf;
use slint::{ComponentHandle, SharedString};
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicU64, Ordering},
};

/// Why the finished stone is not delivered. See the module comment ("Never delivers a wrong
/// stone").
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gui) enum Withheld {
    /// The design does not solve (or its stone has no facets). Carries the solver's sentence.
    Unsolvable(String),
    /// The editor's design changed while the stone was being prepared: the stone would
    /// describe a design the cutter no longer has.
    Stale,
    /// The solve was displaced by a newer request (the solve worker takes one at a time) and
    /// its allowance of retries ran out. The design did not change and its geometry is
    /// unknown, so this is not [`Self::Stale`]: it is only a request that never finished.
    Displaced,
    /// The editor's state was held by a callback that is still running, so nobody could say
    /// what the render context holds. Not a verdict on the design: asking again works.
    Busy,
    /// The viewport changed owner (a Library row or a job view took it) while the stone was
    /// being prepared: the stone would be swapped into another design's scene.
    ViewportMoved,
    /// The solve worker could not be started. Carries the sentence for the user.
    NotStarted(String),
    /// The window was closed before the stone was ready.
    WindowClosed,
}

/// What was asked for and is not done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gui) enum Refused {
    /// A file that was to be exported.
    Export,
    /// A job that was to be added to the render queue.
    AddToQueue,
    /// Curve data that was to be copied.
    CopyCurves,
}

impl Withheld {
    /// Why, as a clause without a full stop: "the editor was busy".
    #[must_use]
    pub(in crate::gui) fn reason(&self) -> String {
        match self {
            Self::Unsolvable(reason) => format!("the design does not solve ({reason})"),
            Self::Stale => "the design changed while the finished stone was being prepared".into(),
            Self::Displaced => "preparing the finished stone was interrupted by a newer \
                                request"
                .into(),
            Self::Busy => "the editor was busy".into(),
            Self::ViewportMoved => "the picture switched to another design while the finished \
                                    stone was being prepared"
                .into(),
            Self::NotStarted(sentence) => {
                sentence.strip_suffix('.').unwrap_or(sentence).to_string()
            }
            Self::WindowClosed => "the window was closed before the finished stone was \
                                   ready"
                .into(),
        }
    }

    /// The sentence for a `refused` request: what did not happen, why, and how to try again.
    #[must_use]
    pub(in crate::gui) fn message(&self, refused: Refused) -> String {
        let (consequence, again) = match refused {
            Refused::Export => ("Nothing was exported", "Start the export again."),
            Refused::AddToQueue => ("Nothing was added", "Add to the queue again."),
            Refused::CopyCurves => ("Nothing was copied", "Copy the curve data again."),
        };
        match self {
            Self::NotStarted(sentence) => format!("{sentence} {consequence}. {again}"),
            // Asking again does not help.
            Self::Unsolvable(_) | Self::WindowClosed => {
                format!("{consequence}: {}.", self.reason())
            }
            Self::Stale | Self::Displaced | Self::Busy | Self::ViewportMoved => {
                format!("{consequence}: {}. {again}", self.reason())
            }
        }
    }
}

/// What [`finished_stone_then`] delivers: `Ok(None)` when the render context already holds
/// the finished stone (the slider is at Finished, or a Library row is on the viewport),
/// `Ok(Some(stone))` when the stone is to be swapped in, `Err` when no honest stone can be
/// delivered ([`Withheld`]).
pub(in crate::gui) type Finished = Result<Option<StoneGeometryBuf>, Withheld>;

/// The refusal for a stone with no facets: a mast list that does not fit the design draws
/// nothing, which an export must not mistake for "nothing to do".
fn no_facets() -> Withheld {
    Withheld::Unsolvable("the finished stone has no facets".to_string())
}

/// What is delivered for `design` with the mast list `masts`.
fn delivered(design: &Design, masts: &[SolvedTier]) -> Finished {
    whole_stone(design, masts).map(Some).ok_or_else(no_facets)
}

/// Whether the editor's design (`live`, its current generation, when known) has moved past
/// `job_generation`. An unknown live generation is never stale: the caller has nothing to
/// compare against, and the design the button was pressed for is a fair answer.
#[must_use]
fn is_stale(job_generation: u64, live: Option<u64>) -> bool {
    live.is_some_and(|live| live != job_generation)
}

/// Whether the picture shows the editor's own design when `owner` holds the render context's
/// plane slot -- the only case in which the Cut slider's cut is what the picture shows. A Library
/// row or a job view on the viewport, or the built-in placeholder cut, is drawn whole whatever
/// the slider says.
#[must_use]
pub(in crate::gui) const fn shows_editor_design(owner: PlanesOwner) -> bool {
    matches!(owner, PlanesOwner::Editor { .. })
}

/// What an export does about the render context's planes, from who owns them (`owner`), the
/// editor's live generation and whether the Cut slider has the design cut back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    /// The context already holds the finished stone of the design: capture it as it stands.
    ContextHolds,
    /// The context's planes are a cut (the slider) or an older edit's (a replan is pending), or
    /// they are not the editor's: build the finished stone of the editor's design.
    Build,
}

/// The [`Plan`] for the context's `owner`. Only the editor's own planes of the live generation
/// at a Finished slider are the finished stone; a context owned by anyone else is another
/// design's scene and the capture keeps it whole.
#[must_use]
const fn plan(owner: PlanesOwner, live: u64, cut: bool) -> Plan {
    match owner {
        PlanesOwner::Editor { generation } if cut || generation != live => Plan::Build,
        _ => Plan::ContextHolds,
    }
}

/// `finished` as it may be delivered when the viewport's owner is `owner` now: a stone built
/// for the editor's design is withheld once the viewport shows something else.
fn revalidated(owner: PlanesOwner, finished: Finished) -> Finished {
    match finished {
        Ok(Some(_)) if !shows_editor_design(owner) => Err(Withheld::ViewportMoved),
        other => other,
    }
}

/// What `ViewportModel.view_owner` holds while a render job's view shows.
pub(in crate::gui) const JOB_OWNS_VIEW: i32 = 3;

/// The number `ViewportModel.view_owner` holds for `owner`: 0 the built-in placeholder, 1 the
/// editor's design, 2 a library design, 3 a render job's view.
#[must_use]
pub(in crate::gui) const fn view_owner_code(owner: PlanesOwner) -> i32 {
    match owner {
        PlanesOwner::Builtin => 0,
        PlanesOwner::Editor { .. } => 1,
        PlanesOwner::Catalogue { .. } => 2,
        PlanesOwner::Job { .. } => JOB_OWNS_VIEW,
    }
}

/// Tells the picture who owns the viewport now (`ViewportModel.view_owner` and
/// `shows_editor_design`), so its "Cut: ..." pill appears only while the picture really is the
/// cut design and the side panel knows whether the picture is view-only. Called wherever the
/// plane slot is claimed from the UI thread.
///
/// A picture that stops being the editor's design cannot stay on the Diagram, which is drawn from
/// that design alone: the view mode goes back to Solid. A picture that is the editor's design, or
/// the placeholder, is not held back from anything, so `view_only_reason` returns to 0 (a design
/// that landed, a Save, a Discard and "Back to <name>" all end here).
pub(in crate::gui) fn push_viewport_owner(ui: &MainWindow, owner: PlanesOwner) {
    // A library row or a job view takes the picture from a preview.
    if matches!(
        owner,
        PlanesOwner::Catalogue { .. } | PlanesOwner::Job { .. }
    ) {
        crate::gui::editor::stone_preview::viewport_taken(ui);
    }
    let code = view_owner_code(owner);
    let viewport = ui.global::<ViewportModel>();
    // This runs for every refresh of the picture; only another owner changes what it offers.
    let changed = viewport.get_view_owner() != code;
    viewport.set_view_owner(code);
    viewport.set_shows_editor_design(shows_editor_design(owner));
    if !is_another_stone(code) {
        viewport.set_view_only_reason(0);
        viewport.set_view_only_text(SharedString::new());
    }
    let preview = ui.global::<SolidPreviewModel>();
    if code != 1 && EditViewMode::from_raw(preview.get_view_mode()) == EditViewMode::Diagram {
        preview.set_view_mode(EditViewMode::Solid.raw());
    }
    if changed {
        crate::gui::editor::picture_changed(ui);
    }
    // "Use for Design" and the design's weight go while another stone has the picture.
    crate::gui::material_reference::design_changed();
}

/// Whether the picture's owner `code` ([`view_owner_code`]) is another stone than the editor's:
/// a library design (2) or a job's view (3).
#[must_use]
pub(in crate::gui::editor) const fn is_another_stone(code: i32) -> bool {
    code == 2 || code == 3
}

/// The whole `design` as a stone, from its mast list `solved`: no solve runs here.
///
/// `None` when the stone is empty (a mast list that does not fit the design): an empty
/// stone would export nothing at all.
#[must_use]
fn whole_stone(design: &Design, solved: &[SolvedTier]) -> Option<StoneGeometryBuf> {
    let stone = cut_slider::cut_geometry(design, Some(solved), None);
    (!stone.planes.is_empty()).then_some(stone)
}

/// The masts in `cached` when they were stored for exactly `generation` and still fit
/// `design`'s tiers.
///
/// An exact generation, unlike `native_io`'s tier-count test: a stone that leaves the
/// program must not be built from the masts of the design one nudge ago.
#[must_use]
fn masts_for_generation(
    cached: Option<&LastSolved>,
    generation: u64,
    design: &Design,
) -> Option<Vec<SolvedTier>> {
    let held = cached?;
    (held.generation == generation && held.masts.len() == design.tiers.len())
        .then(|| held.masts.clone())
}

/// [`masts_for_generation`] over the editor's shared solve cache.
fn read_cached_masts(
    cache: &SolidLastSolved,
    generation: u64,
    design: &Design,
) -> Option<Vec<SolvedTier>> {
    let guard = cache.lock().unwrap_or_else(PoisonError::into_inner);
    masts_for_generation(guard.as_ref(), generation, design)
}

/// Stores `solved` in the shared solve cache as the masts of `generation`, solved for
/// `design`, unless the cache already holds a solve for that generation or a newer one (a slow
/// solve must not overwrite what a later edit has stored).
fn remember_masts(
    cache: &SolidLastSolved,
    generation: u64,
    solved: Vec<SolvedTier>,
    design: &Arc<Design>,
) {
    let mut guard = cache.lock().unwrap_or_else(PoisonError::into_inner);
    if guard
        .as_ref()
        .is_none_or(|held| held.generation < generation)
    {
        *guard = Some(LastSolved::for_design(
            generation,
            solved,
            Arc::clone(design),
        ));
    }
}

/// The copy of the open design the jobs share, with the state of the document it was made at.
struct SharedDesign {
    epoch: u64,
    generation: u64,
    design: Arc<Design>,
}

window_local! {
    /// The open design as the last job got it.
    static SHARED: Option<SharedDesign>, holds: |_| false; // a cache: the next job fills it again
}

/// The open design as a shared copy: one copy per state of the document.
pub(in crate::gui::editor) fn shared_design(state: &EditorState) -> Arc<Design> {
    let epoch = state.design_epoch.load(Ordering::Relaxed);
    let generation = state.generation.load(Ordering::Relaxed);
    SHARED.with_mut(|shared| match shared {
        Some(held) if held.epoch == epoch && held.generation == generation => {
            Arc::clone(&held.design)
        }
        _ => {
            let design = Arc::new(state.design.clone());
            *shared = Some(SharedDesign {
                epoch,
                generation,
                design: Arc::clone(&design),
            });
            design
        }
    })
}

/// The finished stone of a design the Cut slider has cut back, to be built once the
/// design's masts are known.
///
/// Holds a shared copy of the design, so a worker can finish the job without the editor
/// state (which belongs to the UI thread). It holds no masts: they are read from the solve
/// cache where they are used.
pub(in crate::gui) struct FinishedStoneJob {
    design: Arc<Design>,
    /// The editor's generation `design` was read at.
    generation: u64,
    /// The editor's shared solve cache, to read the masts from and to store a fresh solve in.
    cache: Option<SolidLastSolved>,
    /// The editor's live generation counter (the one `EditorState` keeps bumping, shared
    /// with every background job), to tell whether the design moved on while the job waited.
    /// `None` for a job that never checks.
    live_generation: Option<Arc<AtomicU64>>,
    /// The render context whose owner must still be the editor when the stone is delivered.
    /// `None` for a job that never checks.
    viewport: Option<Arc<Mutex<RenderContext>>>,
}

impl FinishedStoneJob {
    /// The job for `design` as of `generation`, whatever the slider says.
    #[must_use]
    const fn for_design(
        design: Arc<Design>,
        generation: u64,
        cache: Option<SolidLastSolved>,
    ) -> Self {
        Self {
            design,
            generation,
            cache,
            live_generation: None,
            viewport: None,
        }
    }

    /// A job for `design` at generation 1, with no cache, no live counter and no viewport.
    #[cfg(test)]
    #[must_use]
    pub(in crate::gui) fn for_test(design: Design) -> Self {
        Self::for_design(Arc::new(design), 1, None)
    }

    /// [`Self::for_test`] for a design that does not solve.
    #[cfg(test)]
    #[must_use]
    pub(in crate::gui) fn unsolvable_for_test() -> Self {
        Self::for_test(unsolvable())
    }

    /// The job for `design` as of `generation`, or `None` when `cut_steps` says nothing is
    /// cut (the value `cut_slider::current_steps` reads: `None` is the finished design).
    #[cfg(test)]
    #[must_use]
    fn when_cut(
        design: Arc<Design>,
        generation: u64,
        cut_steps: Option<usize>,
        cache: Option<SolidLastSolved>,
    ) -> Option<Self> {
        cut_steps?;
        Some(Self::for_design(design, generation, cache))
    }

    /// This job, delivering its stone only while `viewport` still shows the editor's design.
    #[must_use]
    fn watching(mut self, viewport: Arc<Mutex<RenderContext>>) -> Self {
        self.viewport = Some(viewport);
        self
    }

    /// Whether the viewport still shows the editor's design (true for a job that never checks).
    fn viewport_is_editors(&self) -> bool {
        self.viewport
            .as_ref()
            .is_none_or(|viewport| shows_editor_design(RenderContext::lock(viewport).planes_owner))
    }

    /// This job, watching `live` (the editor's generation counter) so it can tell when the
    /// design has moved on.
    #[must_use]
    fn following(mut self, live: Arc<AtomicU64>) -> Self {
        self.live_generation = Some(live);
        self
    }

    /// Whether the editor's design has changed since the job was made.
    fn is_stale(&self) -> bool {
        is_stale(
            self.generation,
            self.live_generation
                .as_ref()
                .map(|live| live.load(Ordering::Relaxed)),
        )
    }

    /// The stone from the cache's current masts, with no solve: `None` without such masts.
    fn stone_at_once(&self) -> Option<Finished> {
        self.cached_masts()
            .map(|masts| delivered(&self.design, &masts))
    }

    /// [`Withheld::Stale`] once the editor moved on, else [`Withheld::Displaced`] once the
    /// caller has a newer request (`superseded`).
    fn still_wanted(&self, superseded: &dyn Fn() -> bool) -> Result<(), Withheld> {
        if self.is_stale() {
            Err(Withheld::Stale)
        } else if superseded() {
            Err(Withheld::Displaced)
        } else {
            Ok(())
        }
    }

    /// Solves the design with `solve` and stores the masts in the shared cache for the next
    /// job. The solve is told to stop once nobody wants it any more.
    fn solve_and_remember(
        &self,
        superseded: &dyn Fn() -> bool,
        solve: &impl Fn(&Design, &SolveControl<'_>) -> Result<Vec<SolvedTier>, String>,
    ) -> Result<Vec<SolvedTier>, Withheld> {
        self.still_wanted(superseded)?;
        let stop = || self.is_stale() || superseded();
        match solve(&self.design, &SolveControl::with_stop(&stop)) {
            // Also for a design the editor has left: right for the generation they describe.
            Ok(solved) => {
                if let Some(cache) = &self.cache {
                    remember_masts(cache, self.generation, solved.clone(), &self.design);
                }
                Ok(solved)
            }
            Err(reason) => {
                // A stopped solve is no verdict on the design.
                self.still_wanted(superseded)?;
                Err(Withheld::Unsolvable(reason))
            }
        }
    }

    /// Finishes the job on the calling thread: from the solve cache when it holds the
    /// design's current masts, otherwise by solving the design. The hover worker serves one
    /// request at a time and files its masts, so no two solves run for it at once.
    /// `superseded` says whether the caller has a newer request.
    ///
    /// Fails with [`Withheld::Unsolvable`] when the design does not solve, with
    /// [`Withheld::Stale`] when the editor's design changed while the job waited and with
    /// [`Withheld::Displaced`] when a newer request came: the caller draws nothing rather
    /// than a stone for another design. Call it from a worker thread only; the UI thread uses
    /// [`finished_stone_then`].
    pub(in crate::gui) fn resolve(
        self,
        superseded: &dyn Fn() -> bool,
    ) -> Result<StoneGeometryBuf, Withheld> {
        self.resolve_with(superseded, |design, control| {
            design
                .solve_with(control)
                .map_err(|error| error.to_string())
        })
    }

    /// [`Self::resolve`] with the solver injected, so a test can count and stop the solves.
    fn resolve_with(
        self,
        superseded: &dyn Fn() -> bool,
        solve: impl Fn(&Design, &SolveControl<'_>) -> Result<Vec<SolvedTier>, String>,
    ) -> Result<StoneGeometryBuf, Withheld> {
        // The cache is read here, after any wait of the caller, not when the job was made.
        let masts = match self.cached_masts() {
            Some(masts) => masts,
            None => self.solve_and_remember(superseded, &solve)?,
        };
        self.still_wanted(superseded)?;
        if !self.viewport_is_editors() {
            return Err(Withheld::ViewportMoved);
        }
        whole_stone(&self.design, &masts).ok_or_else(no_facets)
    }

    /// The cache's masts for this job's design, if it holds current ones.
    fn cached_masts(&self) -> Option<Vec<SolvedTier>> {
        self.cache
            .as_ref()
            .and_then(|cache| read_cached_masts(cache, self.generation, &self.design))
    }
}

/// A one-tier design that cannot be solved: its only tier meets nothing.
#[cfg(test)]
fn unsolvable() -> Design {
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        vec![ConstraintTier {
            angle_deg: 30.0,
            name: "C1".to_string(),
            indices: vec![0.0],
            constraint: MeetConstraint::MeetExisting,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }],
    )
}

/// The job that builds the finished stone an export must use in place of what the render
/// context holds, `Ok(None)` when the context already holds it (see the module comment).
///
/// The context holds it only when the editor owns the viewport, the planes are the live
/// generation's and the slider is at Finished ([`plan`]): a Finished slider over planes of an
/// older edit (a replan is pending) gets a job like a cut one. Cheap: it shares one copy of the
/// design per state of the document, and never reads masts or solves. Reads the editor state with `try_borrow`: a
/// caller on the UI thread can find it held by a callback that is still running, and then the
/// answer is [`Withheld::Busy`], not the context's possibly half-cut planes.
pub(in crate::gui) fn finished_stone_job(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
) -> Result<Option<FinishedStoneJob>, Withheld> {
    let owner = RenderContext::lock(render_ctx).planes_owner;
    if !shows_editor_design(owner) {
        return Ok(None);
    }
    let state = editor_state().ok_or(Withheld::Busy)?;
    let state = state.try_borrow().map_err(|_| Withheld::Busy)?;
    let live = state.generation.load(Ordering::Relaxed);
    let cut_steps = cut_slider::current_steps(ui, &state.design);
    if plan(owner, live, cut_steps.is_some()) == Plan::ContextHolds {
        return Ok(None);
    }
    Ok(Some(
        FinishedStoneJob::for_design(shared_design(&state), live, solid_last_solved())
            .following(Arc::clone(&state.generation))
            .watching(Arc::clone(render_ctx)),
    ))
}

/// What [`finished_stone_then`]'s continuation gets when the solve worker answers: the stone
/// of `design` as of `generation`, unless the design does not solve or the editor has moved
/// past `generation` (`live`, its generation now, when it could be read).
///
/// The masts of a good solve are filed in the cache (`remember`) whether or not the editor
/// moved on: they are right for the generation they describe. A solve that failed for a design
/// the editor has since left says nothing about the design it has now, so it is `Stale`, not
/// `Unsolvable`. A solve displaced by a newer request for the design the editor still has is
/// `Displaced`: neither a verdict on the design nor a change to it. A solve that could not
/// start and a window that was closed are told as what they are, whatever the design did
/// meanwhile.
fn landed(
    design: &Design,
    generation: u64,
    live: Option<u64>,
    result: Result<Vec<SolvedTier>, SolveFailure>,
    remember: impl FnOnce(Vec<SolvedTier>),
) -> Finished {
    let stale = is_stale(generation, live);
    match result {
        Err(SolveFailure::NotStarted(sentence)) => Err(Withheld::NotStarted(sentence)),
        Err(SolveFailure::WindowClosed) => Err(Withheld::WindowClosed),
        Ok(solved) => {
            let stone = delivered(design, &solved);
            remember(solved);
            if stale { Err(Withheld::Stale) } else { stone }
        }
        Err(SolveFailure::Failed(reason)) if !stale => Err(Withheld::Unsolvable(reason)),
        // A displaced solve says nothing about the geometry at all, and the design did not
        // change: it is no verdict on the design, and not "the design changed" either.
        Err(SolveFailure::Superseded) if !stale => Err(Withheld::Displaced),
        // A failure (or a displacement) of a design the editor has since left says nothing
        // about the design it has now.
        Err(SolveFailure::Superseded | SolveFailure::Failed(_)) => Err(Withheld::Stale),
    }
}

/// The girdle width in millimeters and the finished volume in cubic millimeters of the open
/// design from the depths of its present solve; `None` while there is no such solve, the design
/// has no girdle width, or a figure is not usable.
pub(in crate::gui) fn reference_volume_mm3() -> Option<(f64, f64)> {
    let state = editor_state()?;
    let state = state.try_borrow().ok()?;
    if !state.has_design {
        return None;
    }
    let generation = state.generation.load(Ordering::Relaxed);
    let cache = solid_last_solved()?;
    let masts = read_cached_masts(&cache, generation, &state.design)?;
    reference_measurement(&state.design, &masts)
}

/// The window-free half of [`reference_volume_mm3`]: the girdle width and the finished volume of
/// `design` from its solved masts. The volume alone: the whole report would also measure the
/// rough and run the fit check.
fn reference_measurement(design: &Design, masts: &[SolvedTier]) -> Option<(f64, f64)> {
    let width_mm = design.girdle_diameter_mm?;
    let measured = design.finished_volume_mm3_from_solved(masts)?;
    usable_measurement(width_mm, measured)
}

/// The pair as the Material Reference may show it: both figures finite and above zero.
fn usable_measurement(width_mm: f64, volume_mm3: f64) -> Option<(f64, f64)> {
    (width_mm.is_finite() && width_mm > 0.0 && volume_mm3.is_finite() && volume_mm3 > 0.0)
        .then_some((width_mm, volume_mm3))
}

/// Calls `then` with the finished stone an export must use in place of what the render
/// context holds, without ever solving on the calling UI thread. See [`Finished`] for what
/// it gets.
///
/// `then` runs at once when the stone needs no solve: slider at Finished, a Library row on
/// the viewport, or masts in the cache for the design's current generation. Otherwise the
/// solve goes to the editor's solve worker and `then` runs on the UI thread when it lands;
/// `while_solving` runs first, so the caller can say that it is waiting. A stone is only
/// delivered for the design as it still is when the solve lands: if the editor has moved on
/// meanwhile, `then` gets [`Withheld::Stale`] (an export is refused with a sentence; the tilt
/// curves leave it to the newer edit's own request). A solve the worker displaced for a newer
/// request is [`Withheld::Displaced`], worded as the interruption it is.
pub(in crate::gui) fn finished_stone_then(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    while_solving: impl FnOnce(&MainWindow),
    then: impl FnOnce(&MainWindow, Finished) + 'static,
) {
    let job = match finished_stone_job(ui, render_ctx) {
        Ok(Some(job)) => job,
        Ok(None) => {
            then(ui, Ok(None));
            return;
        }
        Err(withheld) => {
            then(ui, Err(withheld));
            return;
        }
    };
    if let Some(finished) = job.stone_at_once() {
        then(ui, finished);
        return;
    }
    while_solving(ui);
    let FinishedStoneJob {
        design,
        generation,
        cache,
        live_generation,
        ..
    } = job;
    let render_ctx = Arc::clone(render_ctx);
    resolve_solve_at(
        ui,
        design,
        generation,
        move |ui, design, result| {
            let live = live_generation
                .as_ref()
                .map(|live| live.load(Ordering::Relaxed));
            let finished = landed(&design, generation, live, result, |solved| {
                if let Some(cache) = &cache {
                    remember_masts(cache, generation, solved, &design);
                }
            });
            // The viewport may have changed hands while the solve ran.
            let owner = RenderContext::lock(&render_ctx).planes_owner;
            then(ui, revalidated(owner, finished));
        },
    );
}

#[cfg(test)]
mod ownership_tests;
#[cfg(test)]
mod tests;
