//! The Solid and Diagram tabs, drawn on the main thread by `pleochroma_solid::preview`.
//!
//! It is the desktop's solid viewport (view modes 0 and 3) and runs the same planner, state
//! machine and rasterizer as the desktop's worker threads. The same design, pose and size
//! therefore give the same pixels.
//!
//! # How a frame comes about
//!
//! [`refresh`] compares what the views last showed (design generation, solve,
//! selection, multi-selection, camera, view size, the view's own options) with
//! the app's state now and does the least work that brings the frame up to date,
//! exactly the desktop's three request kinds:
//! - **replan** (`pleochroma_web_core::solid_refresh::plan_for_theme` + `render_planned`, the
//!   desktop's PLAN worker + `RedrawRequest::Planned`) after an edit, a solve, a selection
//!   change, a Preform/Cut/enlarged-panel change or a switch of High Contrast: the plan comes
//!   from the finished solve in the palette the page shows (`Theme.high-contrast`), so the
//!   Solid picture changes with it (the Diagram tab draws from the same planned frame);
//! - **reproject** (`RedrawRequest::Reproject`) for a camera move, a resize or a
//!   tab switch;
//! - **overlay** (`RedrawRequest::UpdateFacetOverlay`) for hover, click and the
//!   multi-selection highlight.
//!
//! A replan always draws the finished solve; a design the solver cannot solve (or solves
//! with failed tiers) is drawn dimmed with the reason as its status. A design with no
//! usable masts is planned at once
//! when it is small enough to solve on the page (`solve_policy::should_solve_synchronously_for`,
//! or every tier pinned). Otherwise the views keep the last frame, ask the app for a solve
//! (`app::solve::with_solved`, answered by the solve Worker for larger designs) and replan
//! when it arrives.
//!
//! # When [`refresh`] runs
//!
//! On every input in the views (coalesced to one run per event-loop turn by
//! [`request_refresh`]), and from a 100 ms poll while a Solid/Diagram tab is shown
//! -- which is how an edit, undo, load or an asynchronous solve result reaches the
//! views without any other module having to call in.
//!
//! # Direct manipulation
//!
//! [`manip`] adds the desktop's mouse-driven tools to the Solid view: the angle, depth
//! and index drag handles on the selected facet, the Slice tool and pick mode. It hooks into
//! [`refresh`] (`manip::frame_landed` after every shown frame, `manip::expire` before
//! each run, and `replan_now` plans the provisional slice's design while a session
//! exists) and into the click handler; see its own module doc comment.
//!
//! # Show Surface Finish
//!
//! [`surface_overlay`] draws the Show Surface Finish marks (`SurfaceModel`) over the Solid
//! tab's stone and the Render tab's picture, from the shared `pleochroma_editor::surface_finish`
//! marks. It follows every shown frame here, the camera, the render size, the tab, a finish
//! edit and the Faceting Machine preference.
//!
//! # Crystal Axis overlay
//!
//! [`axis_overlay`] draws the stone's Crystal Axis (and a biaxial stone's Second Axis, Y line,
//! optic axes and silk directions) over the Render, Solid and Diagram pictures
//! (`CrystalAxisModel`), placed with the shared `pleochroma_editor::manipulate::crystal_axis`
//! rules, and owns the toolbar pills' switch. It follows every shown frame here, the Render
//! camera and picture size, the tab, the design and settings, the link switch and the poll.
//!
//! # Preview candidates
//!
//! [`show_candidate`] puts a design on the Solid tab as a preview candidate instead of the open
//! design: a Design Paths preview ([`PreviewNotice::PathsPreviewed`], whose first shown frame
//! raises `PATHS_PREVIEWED`) or a Trials row preview ([`PreviewNotice::Quiet`], no lesson
//! event). [`refresh`]'s replan then plans that design from the masts the run solved it with
//! (`ReplanBasis::Current`) with no selected tier and no cut steps, at the live camera.
//! [`end_candidate`] (a preview ended, an edit, New/Open/Load) puts the open design back; the
//! solve cache and the manipulation tools stay the open design's.
//!
//! # Cutting Mode's step pictures
//!
//! Cutting Mode (`crate::editor::cutting_mode`) shows the stone after each step through the
//! Solid view's own picture (`SolidModel.frame`). [`hold_for_cutting`] takes a note of the view
//! (tab, camera, selection, Cut slider) and switches to the Solid tab with the camera fitted to
//! the rough; [`show_cut_step`] sets the step's `cut_steps` (the planner draws the stone after
//! that many steps in cutting order, concave tiers included, through
//! `pleochroma_solid::preview::view::ReplanInputs::cut_steps`) and selects the step's tier row;
//! [`release_for_cutting`] puts everything back.
//!
//! # The Cut slider
//!
//! The toolbar's Cut slider walks the same cutting steps in the same order as Cutting Mode:
//! handle `k` is the stone after the first `k` steps, so slider position `k` and Cutting Mode
//! step `k` draw one stone. `SolidModel.tier-cutoff` stores the position in the desktop's
//! encoding (`-1` finished, `-2` rough, `n >= 0` through steps `0..=n`). `cut_slider::publish`
//! writes the step count, handle and label from it on every refresh, and `refresh` hands the
//! planner `cut_steps`, never a table-row cutoff. The mapping is in
//! `pleochroma_web_core::cut_slider`.
//!
//! # Selection API (for the tier table)
//!
//! - `WebApp::selected_tier: Option<usize>` is the selected tier. A click on a
//!   facet (Solid) or a facet fill (Diagram) sets it; a click that misses clears
//!   it; Escape clears it; Up/Down/PageUp/PageDown step it. Like the desktop, every
//!   such plain selection also empties `EditorSession::multi_selected`.
//! - `EditorSession::multi_selected` is the Ctrl+click group; its tiers' facets
//!   are outlined in both views.
//! - Change either and the views follow within one poll; call
//!   [`request_refresh`] (or [`select_tier`], which also applies the desktop's
//!   multi-selection rule) for an immediate redraw.
//! - The last index-wheel tooth clicked in the Diagram is
//!   `SolidModel.clicked-tooth`.

pub mod axis_overlay;
mod cut_slider;
mod input;
mod manip;
mod present;
mod refresh;
pub mod state;
pub mod surface_overlay;

use crate::{
    AppModel, AppWindow, ManipulateModel, SolidModel,
    app::{Ctx, state::WebApp},
};
use pleochroma::geometry::{
    meet_solver::SolvedTier,
    stone_metrics::{SolidStatus, build_solid_mesh},
};
use pleochroma_cut_core::Design;
use pleochroma_solid::preview::{DEFAULT_MESH_BOUNDING_RADIUS, camera};
use pleochroma_web_core::views_state::PreviewNotice;
use slint::{ComponentHandle, Timer, TimerMode};
use std::{cell::RefCell, collections::BTreeSet, rc::Rc, time::Duration};

pub use manip::{handles_resized, pick_session};
pub use refresh::refresh;

/// How often the views check the app state for changes they did not cause.
const POLL_INTERVAL: Duration = Duration::from_millis(100);

thread_local! {
    /// The views' pipeline and last-frame state (single-threaded, like `WebApp`).
    pub static VIEWS: RefCell<state::ViewsState> = RefCell::new(state::ViewsState::default());
    /// The one-shot timer [`request_refresh`] restarts, so a burst of input events
    /// in one event-loop turn draws once.
    static REFRESH_TIMER: Timer = Timer::default();
    /// The poll timer (kept alive for the page's lifetime).
    static POLL_TIMER: Timer = Timer::default();
}

/// Wires the `SolidModel` callbacks and starts the poll. Call once, after
/// `app::callbacks::wire`.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    input::wire(ui, ctx);
    manip::wire(ui, ctx);
    surface_overlay::wire(ui, ctx);
    axis_overlay::wire(ui, ctx);
    let poll = ctx.clone();
    POLL_TIMER.with(|timer| {
        timer.start(TimerMode::Repeated, POLL_INTERVAL, move || refresh(&poll));
    });
}

/// Brings the Solid/Diagram view up to date on the next event-loop turn;
/// repeated calls within one turn coalesce into one [`refresh`].
pub fn request_refresh(ctx: &Ctx) {
    let ctx = ctx.clone();
    REFRESH_TIMER.with(|timer| {
        timer.start(TimerMode::SingleShot, Duration::ZERO, move || refresh(&ctx));
    });
}

/// Forgets that the current generation's solve was asked for and plans the view again, for a
/// solve that ended without an answer.
pub fn ask_again(ctx: &Ctx) {
    VIEWS.with(|cell| {
        let mut views = cell.borrow_mut();
        views.replacements.forget_requests();
        views.force_replan = true;
    });
    request_refresh(ctx);
}

/// Draws `design` on the Solid tab as a preview candidate instead of the open design. The
/// next refresh plans it from `masts` (`ReplanBasis::Current`) with no selected tier and no cut
/// steps, at the live camera; [`end_candidate`] puts the open design back.
///
/// `notice` says whether the candidate's first shown frame raises `PATHS_PREVIEWED`
/// ([`PreviewNotice::PathsPreviewed`], a Design Paths preview) or no lesson event
/// ([`PreviewNotice::Quiet`], a Trials row preview).
pub fn show_candidate(
    ctx: &Ctx,
    design: Rc<Design>,
    masts: Vec<SolvedTier>,
    notice: PreviewNotice,
) {
    let epoch = ctx.state.try_borrow().ok().map(|app| app.design_epoch);
    let ui = ctx.ui.upgrade();
    VIEWS.with(|cell| {
        let views = &mut *cell.borrow_mut();
        // Where no solid frame of this design was drawn yet, the first refresh would take the
        // design for a new one and drop the candidate with what it forgets.
        if let Some(epoch) = epoch {
            views.observe_design(epoch, ui.as_ref());
        }
        views.candidate = Some(state::Candidate {
            design,
            masts,
            notice,
            announced: false,
        });
        views.force_replan = true;
    });
    request_refresh(ctx);
}

/// Ends a preview candidate: the open design is drawn again on the next refresh.
pub fn end_candidate(ctx: &Ctx) {
    let was = VIEWS.with(|cell| {
        let mut views = cell.borrow_mut();
        let had = views.candidate.take().is_some();
        if had {
            views.force_replan = true;
        }
        had
    });
    if was {
        request_refresh(ctx);
    }
}
/// Selects `tier` (or nothing) the way a plain click does on the desktop: sets
/// `WebApp::selected_tier`, empties `EditorSession::multi_selected`, redraws and moves
/// the Tune view's selection to the same tier.
pub fn select_tier(ctx: &Ctx, tier: Option<usize>) {
    // A typed offset or note belongs to the tier before. A refused one stays for it.
    let _ = crate::editor::inspector::settle_annotations(ctx);
    {
        let mut app = ctx.state.borrow_mut();
        let tier_count = app
            .design
            .as_ref()
            .map_or(0, |d| d.session.design.tiers.len());
        app.selected_tier = tier.filter(|&t| t < tier_count);
        if let Some(design) = app.design.as_mut() {
            design.session.multi_selected.clear();
        }
    }
    request_refresh(ctx);
    crate::editor::tune::selection_changed(ctx);
}

/// Writes the Meet Point row into `ManipulateModel` (whether the selected tier can take a
/// pick and why not) and `InspectorModel` (its state, chip, note and button hints) for the
/// selected tier (`views::manip::pick::publish_row`). Called after every inspector push so
/// the row follows a selection change at once.
pub fn publish_pick_row(ui: &AppWindow, app: &WebApp) {
    manip::pick::publish_row(ui, app);
}

/// The Solid tab's index in `AppModel.view-tab`.
const SOLID_TAB: i32 = 1;

/// `SolidModel.tier-cutoff` for the whole design.
const CUTOFF_ALL: i32 = -1;

/// What the views showed before Cutting Mode took them, for [`release_for_cutting`].
#[derive(Debug, Clone)]
pub struct HeldView {
    /// `AppModel.view-tab`.
    tab: i32,
    /// The shared camera: yaw, pitch and distance.
    camera: (f32, f32, f32),
    /// The selected tier.
    selected_tier: Option<usize>,
    /// The Ctrl+click multi-selection.
    multi_selected: BTreeSet<usize>,
    /// `SolidModel.tier-cutoff`, the Cut slider.
    tier_cutoff: i32,
}

/// The distance from the centre to the farthest corner of the design's rough, `None` when its
/// planes close no solid. No step draws a stone bigger than this one.
fn rough_radius(design: &Design) -> Option<f64> {
    match build_solid_mesh(&design.preform.planes()) {
        SolidStatus::Closed(mesh) => Some(
            mesh.positions
                .iter()
                .map(|position| position.length())
                .fold(0.0_f64, f64::max),
        ),
        _ => None,
    }
}

/// Takes the views for Cutting Mode: the Solid tab (the Diagram and the Render tab draw no
/// step pictures), the Slice tool off, nothing selected, the Cut slider at "all", and the
/// camera on the standard 3/4 pose fitted to the rough, so the stone after every step is whole
/// in the picture. Returns what was there, to give back with [`release_for_cutting`].
///
/// `None` when the page is going away.
pub fn hold_for_cutting(ctx: &Ctx) -> Option<HeldView> {
    let ui = ctx.ui.upgrade()?;
    let manip = ui.global::<ManipulateModel>();
    if manip.get_slice_mode() {
        // The Slice tool plans its own provisional design, which has no steps.
        manip.set_slice_mode(false);
        manip.invoke_slice_toggled();
    }
    let solid = ui.global::<SolidModel>();
    let app_model = ui.global::<AppModel>();
    let held = {
        let mut app = ctx.state.borrow_mut();
        let held = HeldView {
            tab: app_model.get_view_tab(),
            camera: (app.view.yaw, app.view.pitch, app.view.distance),
            selected_tier: app.selected_tier,
            multi_selected: app
                .design
                .as_ref()
                .map_or_default(|design| design.session.multi_selected.clone()),
            tier_cutoff: solid.get_tier_cutoff(),
        };
        let radius = app
            .design
            .as_ref()
            .and_then(|design| rough_radius(&design.session.design))
            .unwrap_or(DEFAULT_MESH_BOUNDING_RADIUS);
        let pose = camera::standard_view(
            camera::StandardView::Fit,
            camera::RESET_POSE,
            radius,
            camera::FreeBand::FULL,
        )
        .pose;
        app.view.yaw = pose.yaw;
        app.view.pitch = pose.pitch;
        app.view.distance = pose.distance;
        app.selected_tier = None;
        if let Some(design) = app.design.as_mut() {
            design.session.multi_selected.clear();
        }
        held
    };
    if solid.get_tier_cutoff() != CUTOFF_ALL {
        solid.set_tier_cutoff(CUTOFF_ALL);
    }
    if held.tab != SOLID_TAB {
        app_model.set_view_tab(SOLID_TAB);
        app_model.invoke_view_tab_changed(SOLID_TAB);
    }
    request_refresh(ctx);
    Some(held)
}

/// Shows the stone after a step: `cut_steps` is the number of steps cut (`None` for the
/// finished stone, `Some(0)` for the rough), `tier_row` the tier-table row of the step, which
/// is selected so the picture highlights its facets (a concave row has no facet to highlight
/// here yet and selects nothing).
pub fn show_cut_step(ctx: &Ctx, cut_steps: Option<usize>, tier_row: Option<usize>) {
    VIEWS.with(|cell| cell.borrow_mut().cut_steps = cut_steps);
    {
        let mut app = ctx.state.borrow_mut();
        let tier_count = app
            .design
            .as_ref()
            .map_or(0, |design| design.session.design.tiers.len());
        app.selected_tier = tier_row.filter(|&row| row < tier_count);
    }
    request_refresh(ctx);
}

/// Gives the views back the way [`hold_for_cutting`] found them.
pub fn release_for_cutting(ctx: &Ctx, held: &HeldView) {
    VIEWS.with(|cell| cell.borrow_mut().cut_steps = None);
    {
        let mut app = ctx.state.borrow_mut();
        let tier_count = app
            .design
            .as_ref()
            .map_or(0, |design| design.session.design.tiers.len());
        (app.view.yaw, app.view.pitch, app.view.distance) = held.camera;
        app.selected_tier = held.selected_tier.filter(|&tier| tier < tier_count);
        if let Some(design) = app.design.as_mut() {
            design.session.multi_selected = held
                .multi_selected
                .iter()
                .copied()
                .filter(|&tier| tier < tier_count)
                .collect();
        }
    }
    if let Some(ui) = ctx.ui.upgrade() {
        let solid = ui.global::<SolidModel>();
        if solid.get_tier_cutoff() != held.tier_cutoff {
            solid.set_tier_cutoff(held.tier_cutoff);
        }
        let app_model = ui.global::<AppModel>();
        if app_model.get_view_tab() != held.tab {
            app_model.set_view_tab(held.tab);
            app_model.invoke_view_tab_changed(held.tab);
        }
    }
    request_refresh(ctx);
}
