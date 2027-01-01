//! The guided tutorials (Help > Tutorials..., and the empty state's walkthrough link): the lesson
//! runner.
//!
//! It pushes the running lesson's steps into `ui/models/guide_model.slint`'s `GuideModel`, judges
//! the current step from state, takes the UI events a step may wait for, starts a lesson (arranging
//! the design it begins with) and keeps the reader's place across a reload.
//!
//! # Shared catalogue
//!
//! The lessons are `pleochroma_editor::guide`'s catalogue (`GuideCatalog`). The browser shows
//! each lesson through the web overlay (`GuideCatalog::web_guide`): the browser's own wording,
//! the steps it cannot do left out, its lock groups. Which lessons are offered is the shared
//! offer table (`WebLibrary`, held by `pleochroma_web_core::guide_runner::Offers`), and the
//! browser lists exactly those ([`with_offers`], `editor::tutorials`). Every step is
//! indexed in the web view of its lesson, never in the catalogue's (an omitted step shifts
//! the later indices).
//!
//! The ten-step worked example ("New Design Walkthrough") is one of those lessons and runs through
//! the same code; `GuideModel.start()` starts it.
//!
//! The Slint side owns navigation (`start-guide` / `next` / `back` / `close`, the short "Done"
//! moment before an automatic advance) and every lock: each control ANDs a
//! `GuideModel.allows-*()` helper into its own `enabled`, driven by the current step's `allow`
//! flags `push_guide` pushes. Rust's jobs are the content, reporting reached goals through
//! `GuideModel.notify`, the events, the launch, and the tab session. The Render, Solid and
//! Diagram view tabs are never locked.
//!
//! # Which action reports what
//!
//! Goals are judged from STATE, never from which button was clicked, so every route to a
//! goal counts (quick add, the inspector form, an inline edit, undo / redo, a drag, the
//! auto-solve), and a rejected form -- which never changes the design -- can never
//! advance. [`check_progress`] is the one evaluation (`judge::goal_is_met` over the web's
//! `GoalContext`); it runs
//!
//! - at the end of every edit ([`super::edit::finish_edit`]: tier added / edited / removed,
//!   Apply Material, Apply Yield Inputs, orbit tools, Optimize / Retarget applied, ...);
//! - after an undo or redo, and after a design is opened or restored;
//! - when a solve finishes (`app::solve::finish`: "Solve and check", whether the button or
//!   the auto-solve ran it);
//! - whenever the tier table sees the design or its solve change (its 100 ms poll: a drag
//!   in the Solid view, anything not listed above);
//! - when a step is entered (`GuideModel.step-entered`), so a goal that is already met
//!   completes without waiting for another edit;
//! - when Render Settings change (`render::panel::on_edited`), so choosing the renderer under
//!   QUALITY completes a step that names it;
//! - every 300 ms while the current step's goal reads the view tab or the inspector tab, which
//!   change without the design changing (`GuideModel.poll`).
//!
//! A goal that is an EVENT rather than a state ([`raise`]) is reported by the place the action
//! succeeds, with a name from `pleochroma_editor::guide::EVENTS`. `NEW_DESIGN_CREATED`
//! (`pleochroma_editor::guide::NEW_DESIGN_CREATED`) comes from the New Design dialog and the
//! gallery; the browser raises `tutorials_opened` itself.
//!
//! # The web's stage
//!
//! A step's "Show Me Where" sets up the view tab and inspector tab the step needs. The web has
//! three view tabs and five inspector tabs; `judge` maps the shared stage onto them, the panel
//! offers the button when the window shows something else, and `apply_stage` goes there. The
//! library panel, accordion sections, Parameters dock and camera pose are the desktop's and
//! are ignored. A stage that says how the Optimize tab's Keep the Design's Look switch stands
//! sets the tick on step entry and on Show Me Where. A stage that names a History view puts
//! the History tab on that view when it stands on another, on step entry and on Show Me
//! Where. A stage that names an Optimize view picks that view at the top of the Optimize tab
//! when another view is showing, on step entry (not when going Back to the step) and on Show
//! Me Where.
//!
//! # Starting a lesson
//!
//! [`start_guide`] asks `plan_start` what the lesson begins with. A lesson that needs a design says
//! so in a toast; a lesson that starts from a new design creates it the way the New Design dialog
//! does (the unsaved-changes guard first) and opens when the design has arrived; a lesson on the
//! open design opens at once.
//!
//! # Next does it for me
//!
//! A step with a recipe (`GuideStep::perform`) gets a Next button that does the step: `perform`
//! maps the recipe onto the page's own controls (the Tier form, the table's Solve and Delete,
//! Apply Material, the view tabs, ...), and a recipe the page cannot do keeps Skip Step. The
//! mapping is `pleochroma_web_core::guide_perform`; [`register_performer`] is how it plugs in.
//!
//! # Tab session
//!
//! Open / lesson / step / collapsed / the dragged panel position are stored as JSON under
//! `localStorage["pleochroma.guide.v2"]` (`pleochroma_web_core::storage_keys::GuidePlace`; with
//! `localStorage` blocked, in `sessionStorage`), written a moment after any of them changes and
//! read back by [`restore`]. Without a v2 entry, the legacy `pleochroma.guide.v1` entry is
//! read. The finished lessons are `editor::tutorials`'.

mod launch;
mod perform;
mod place;
mod stage;

use crate::{
    AppModel, AppWindow, GuideAllow, GuideModel, GuideStepData, InspectorModel, OptimizeModel,
    PreferencesModel, TutorialsModel,
    app::{
        Ctx,
        state::{SolveState, WebApp},
    },
    editor::tutorials,
};
pub use launch::start_guide;
use launch::{evaluate_launch, install_lesson_design, perform as perform_step, perform_tick};
pub use place::restore;
use place::schedule_save;
use pleochroma_editor::guide::{
    Group, Guide, GuideStep, HistoryView, Interface, NEW_DESIGN_CREATED, WebLibrary,
};
use pleochroma_web_core::{
    guide_event_log::EventLog,
    guide_judge::{self as judge, UiFacts},
    guide_runner::{AllowFlags, Launch, Offers, step_view},
};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, VecModel};
use stage::{
    apply_optimize_view, apply_stage, check_stage_alignment, current_lesson, current_wanted,
    optimize_view_now,
};
use std::{cell::RefCell, time::Duration};

/// Quiet time before a change of the guide's state is written.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(300);

/// How long the guide keeps trying to re-check a step while the app state is being written.
const RECHECK_AFTER: Duration = Duration::from_millis(50);

/// How many 300 ms ticks Next waits for a step it is doing for the learner before it gives up
/// (a solve can take a few seconds).
const PERFORM_PATIENCE_TICKS: u32 = 20;

/// What Next does for the learner on a step with a recipe: runs it through the editor's own paths
/// and returns whether it ran.
///
/// Registered by [`register_performer`]; the step then completes the usual way once its goal holds.
pub type Performer = fn(&Ctx, &GuideStep) -> bool;

/// One step of one run of a lesson. An action that answers later carries it, and counts only
/// while that run still stands on that step ([`raise_for`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LessonStep {
    /// Which run of a lesson: every start and every restored place is a new one.
    pub run: u64,
    step: i32,
}

/// What the runner remembers between a lesson's steps.
struct Runtime {
    /// Counts the lessons opened and restored ([`LessonStep::run`]).
    run: u64,
    /// The lessons the browser offers: the catalogue, whether the web library exists and the
    /// offered lessons' web views (see [`set_library_available`]).
    offers: Offers,
    /// The running lesson as the web shows it.
    active: Option<Guide>,
    /// The UI events reported since the current step began.
    events: EventLog,
    /// The lesson waiting for its starting design.
    launch: Option<Launch>,
    /// What Next does on a step with a recipe, once the executor is registered.
    performer: Option<Performer>,
    /// Ticks since the press of Next that is doing a step.
    perform_ticks: u32,
}

impl Runtime {
    fn new() -> Self {
        Self {
            run: 0,
            offers: Offers::new(),
            active: None,
            events: EventLog::default(),
            launch: None,
            performer: None,
            perform_ticks: 0,
        }
    }
}

thread_local! {
    /// The runner's state. Slint callbacks all run on the UI thread, so this lives in a
    /// `thread_local`. Nothing calls into Slint while it is borrowed (a Slint callback could
    /// re-enter Rust), and nothing hands out the borrow.
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::new());

    /// Debounces the storage write (restarting the same timer is what makes it a
    /// debounce).
    static SAVE: Timer = Timer::default();
}

fn with<R>(f: impl FnOnce(&mut Runtime) -> R) -> R {
    RUNTIME.with_borrow_mut(f)
}

/// The events reported since the current step began, oldest first.
#[must_use]
pub fn reported_events() -> Vec<String> {
    with(|rt| rt.events.as_slice().to_vec())
}

/// Tells the runner that the web library exists (or no longer does). The library lessons and
/// the lessons built from a library design are offered from then on; an open tutorial browser
/// lists them at once.
pub fn set_library_available(ctx: &Ctx, available: bool) {
    // The runner's borrow ends before the window is told: re-listing reads the offers.
    let changed = with(|rt| rt.offers.set_library(available));
    if changed && let Some(ui) = ctx.ui.upgrade() {
        ui.global::<TutorialsModel>().invoke_refresh();
    }
}

/// Whether the browser's library store exists (the offers' [`WebLibrary::Available`]), as the
/// library screen's probe reported it.
#[must_use]
pub fn library_available() -> bool {
    with(|rt| rt.offers.library() == WebLibrary::Available)
}

/// Runs `read` on the browser's offers ([`Offers::offered`] lists the lessons as it shows
/// them, in the learning path's order). Nothing calls into Slint inside `read`.
#[must_use]
pub fn with_offers<R>(read: impl FnOnce(&Offers) -> R) -> R {
    with(|rt| read(&rt.offers))
}

/// Lesson `id` as the browser shows it, or `None` when it is not offered. The lesson is
/// cloned once; start, launch and restore each call it once.
#[must_use]
pub fn web_guide(id: &str) -> Option<Guide> {
    with(|rt| rt.offers.web_guide(id).cloned())
}

/// Registers the executor behind Next on a step with a recipe (`perform`, from [`wire`]).
/// Until then every action step keeps its Skip Step button.
pub fn register_performer(ui: &AppWindow, performer: Performer) {
    with(|rt| rt.performer = Some(performer));
    ui.global::<GuideModel>().set_performer_ready(true);
}

/// The lock groups a step leaves open (`pleochroma_web_core::guide_runner::AllowFlags`) as the
/// Slint `GuideAllow` struct. The web locks no view tab, so `GuideAllow` has no field for
/// `Group::ViewTabs`.
const fn guide_allow(allow: AllowFlags) -> GuideAllow {
    GuideAllow {
        new_design: allow.allows(Group::NewDesign),
        tier_form: allow.allows(Group::TierForm),
        tier_table: allow.allows(Group::TierTable),
        design_settings: allow.allows(Group::DesignSettings),
        solve: allow.allows(Group::Solve),
        preform_tab: allow.allows(Group::PreformTab),
        advanced: allow.allows(Group::Advanced),
        file_ops: allow.allows(Group::FileOps),
        history: allow.allows(Group::History),
        concave_tier: allow.concave_tier(),
    }
}

/// Step number `index` of its lesson as the Slint `GuideStepData` the panel renders
/// (`pleochroma_web_core::guide_runner::step_view`). `step` is from the web view, already in the
/// browser's words.
fn step_data(index: usize, step: &GuideStep) -> GuideStepData {
    let view = step_view(index, step);
    let actions: Vec<SharedString> = view
        .actions
        .iter()
        .map(|action| SharedString::from(action.as_str()))
        .collect();
    GuideStepData {
        title: view.title.as_str().into(),
        intro: view.intro.as_str().into(),
        actions: ModelRc::new(VecModel::from(actions)),
        check: view.check.as_str().into(),
        why: view.why.as_str().into(),
        waiting: view.waiting.as_str().into(),
        highlight_target: view.highlight_target.as_str().into(),
        completion: view.completion.as_str().into(),
        watches_ui: view.watches_ui,
        performable: view.performable,
        allow: guide_allow(view.allow),
    }
}

/// Pushes `guide`'s steps, id and title into `GuideModel` (without opening the panel).
fn push_guide(ui: &AppWindow, guide: &Guide) {
    let steps: Vec<GuideStepData> = guide
        .steps
        .iter()
        .enumerate()
        .map(|(index, step)| step_data(index, step))
        .collect();
    let model = ui.global::<GuideModel>();
    model.set_steps(ModelRc::new(VecModel::from(steps)));
    model.set_guide_id(guide.id.as_str().into());
    model.set_guide_title(guide.title.as_str().into());
}

/// Pushes `guide`, makes it the running lesson and opens its first step. Any lesson that was
/// open is replaced.
pub fn open_guide(ui: &AppWindow, guide: &Guide) {
    push_guide(ui, guide);
    with(|rt| {
        rt.run += 1;
        rt.active = Some(guide.clone());
        rt.events.clear();
        rt.perform_ticks = 0;
    });
    ui.global::<GuideModel>().invoke_begin();
}

/// Whether the design's current solve is a closed solid: the editor's own "solved"
/// verdict that is not a problem.
fn solved_closed(app: &WebApp) -> bool {
    app.current_solved().is_some() && matches!(app.solve, SolveState::Solved { problem: false, .. })
}

/// What the window and the app state say besides the design, for `step`'s goal.
fn ui_facts(ui: &AppWindow, app: &WebApp, step: &GuideStep) -> UiFacts {
    let closed = solved_closed(app);
    // A goal that compares solved depths is given the depths of the cached solve, and only
    // once the editor reports a closed solid.
    let masts: Option<Vec<f64>> = if closed && step.goal.wants_solved_masts() {
        app.current_solved()
            .map(|tiers| tiers.iter().map(|tier| tier.mast).collect())
    } else {
        None
    };
    let m = ui.global::<OptimizeModel>();
    let simple = ui.global::<PreferencesModel>().get_simple_mode();
    let large_handles = ui.global::<PreferencesModel>().get_large_handles();
    let high_contrast = ui.global::<PreferencesModel>().get_high_contrast();
    let inspector = ui.global::<InspectorModel>();
    UiFacts {
        multi_selected: app
            .design
            .as_ref()
            .map(|d| d.session.multi_selected.clone()),
        solved_closed: closed,
        view_tab: ui.global::<AppModel>().get_view_tab(),
        inspector_tab: inspector.get_tab(),
        inspector_collapsed: inspector.get_collapsed(),
        render_engine: app.settings.engine,
        masts,
        optimize_aim: judge::optimize_aim_of(
            &m.get_weight_windowing(),
            &m.get_weight_extinction(),
            &m.get_weight_tilt_brilliance(),
            m.get_weight_yield(),
        ),
        interface: Some(if simple {
            Interface::Simple
        } else {
            Interface::Advanced
        }),
        high_contrast: Some(high_contrast),
        larger_handles: Some(large_handles),
        history_view: HistoryView::from_index(inspector.get_history_view()),
        optimize_view: optimize_view_now(ui),
        library_narrowed: Some(crate::library::is_narrowed()),
        rough_axis_known: crate::planner::rough_axis_known(),
    }
}

/// Reports an event: it counts for the rest of the current step, and the step is re-checked
/// at once. Does nothing while no lesson is open or starting.
///
/// This is the one entry point for the lessons' events (`pleochroma_editor::guide::EVENTS`, and
/// the Deep Solve and cutting events of `solving_events` / `viewing_events`): call it from the
/// place the action succeeds, after the state is updated. Safe to call from anywhere on the UI
/// thread, including while the app state is borrowed: the re-check then waits a moment and tries
/// once more, and every later refresh re-checks anyway. The Slint side raises the same events
/// with `GuideModel.event("name")`.
pub fn raise(ctx: &Ctx, name: &str) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let open = ui.global::<GuideModel>().get_open();
    let launching = with(|rt| rt.launch.is_some());
    if !open && !launching {
        return;
    }
    with(|rt| rt.events.record(name));
    // The design a lesson may have asked for is here: open it before the re-check.
    if name == NEW_DESIGN_CREATED && mark_arrived() {
        evaluate_launch(ctx);
    }
    check_now(ctx);
}

/// The step the open lesson stands on, or `None` while no lesson is open. Read it when the
/// learner acts, before anything that answers later is started.
#[must_use]
pub fn current_step(ctx: &Ctx) -> Option<LessonStep> {
    let ui = ctx.ui.upgrade()?;
    let guide = ui.global::<GuideModel>();
    guide.get_open().then(|| LessonStep {
        run: with(|rt| rt.run),
        step: guide.get_step_index(),
    })
}

/// [`raise`] for an action that was asked for on `asked`: reported only while that run of the
/// lesson still stands on that step, so a late answer earns nothing in another one.
pub fn raise_for(ctx: &Ctx, asked: Option<LessonStep>, name: &str) {
    if asked.is_some() && current_step(ctx) == asked {
        raise(ctx, name);
    }
}

/// Reports `key` as an event, the same as [`raise`].
pub fn notify(ctx: &Ctx, key: &str) {
    raise(ctx, key);
}

/// Notes that the design a launch waits for has been installed. Returns whether a launch is in
/// progress.
fn mark_arrived() -> bool {
    with(|rt| {
        rt.launch.as_mut().is_some_and(|launch| {
            launch.design_arrived = true;
            true
        })
    })
}

/// Evaluates the current lesson step's goal against the design and reports it to
/// `GuideModel.notify` when reached.
///
/// A no-op while the guide is closed, on a manual step (its goal never reads as reached), or while
/// the current step already shows "Done". Safe to call while something else holds the state (it
/// then does nothing: every writer ends in a refresh that calls it again).
pub fn check_progress(ctx: &Ctx) {
    run_check(ctx);
}

/// [`check_progress`]'s work. Returns `false` when the app state was being written and the check
/// could not run.
fn run_check(ctx: &Ctx) -> bool {
    let Some(ui) = ctx.ui.upgrade() else {
        return true;
    };
    let guide = ui.global::<GuideModel>();
    if !guide.get_open() || guide.get_step_done() {
        return true;
    }
    let Ok(index) = usize::try_from(guide.get_step_index()) else {
        return true;
    };
    let Ok(app) = ctx.state.try_borrow() else {
        return false;
    };
    let design = app.design.as_ref().map(|design| &design.session.design);
    let events = reported_events();
    let met = with(|rt| {
        let step = rt.active.as_ref()?.steps.get(index)?;
        let facts = ui_facts(&ui, &app, step);
        Some(judge::goal_is_met(step, design, &facts, &events))
    });
    drop(app);
    if met == Some(true) {
        guide.invoke_notify(guide.get_current().completion);
    }
    true
}

/// Re-checks the current step against the state as it is now: the stage first, then the goal.
fn check_now(ctx: &Ctx) {
    if let Some(ui) = ctx.ui.upgrade() {
        check_stage_alignment(&ui);
    }
    if !run_check(ctx) {
        // Someone is writing the state right now; their refresh ends in a check of its own,
        // and one more try a moment later covers a caller that does not refresh.
        let c = ctx.clone();
        Timer::single_shot(RECHECK_AFTER, move || {
            run_check(&c);
        });
    }
}

/// Applies the Optimize tab's Keep the Design's Look switch when the step's stage says how it
/// stands.
fn apply_keep_look(ui: &AppWindow, wanted: judge::Wanted) {
    if let Some(keep) = wanted.keep_look {
        ui.global::<OptimizeModel>().set_keep_look(keep);
    }
}

/// Opens the History tab on the view a step's stage names when the tab stands on another
/// view.
pub(super) fn apply_history_view(ui: &AppWindow, view: HistoryView) {
    let index = view.index();
    let model = ui.global::<InspectorModel>();
    if model.get_history_view() != index {
        model.set_history_view(index);
        model.set_tab(crate::editor::history::HISTORY_TAB);
        model.set_collapsed(false);
    }
}

/// A step was entered (start, Next, an automatic advance, Back): forget the events of the step
/// before and re-check the step's goal and stage.
fn step_entered(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<GuideModel>();
    let revisiting = model.get_revisiting();
    if let Ok(index) = usize::try_from(model.get_step_index()) {
        with(|rt| {
            if let Some(active) = &rt.active {
                rt.events.enter(active, index, revisiting);
            }
            rt.perform_ticks = 0;
        });
    }
    if let Some(wanted) = current_wanted(&ui) {
        apply_keep_look(&ui, wanted);
        if let Some(view) = wanted.history_view {
            apply_history_view(&ui, view);
        }
    }
    if !revisiting && let Some((guide, index)) = current_lesson(&ui) {
        apply_optimize_view(&ui, &guide, index);
    }
    check_now(ctx);
}

/// The 300 ms tick while a lesson is open: the stage always, the goal when it reads UI state.
fn poll(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    check_stage_alignment(&ui);
    if ui.global::<GuideModel>().get_current().watches_ui {
        run_check(ctx);
    }
}

/// Registers the runner's callbacks and the tutorial browser's. The steps are pushed when a
/// lesson starts ([`start_guide`]) or the stored place is restored ([`restore`]).
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let guide = ui.global::<GuideModel>();

    let c = ctx.clone();
    guide.on_start_guide(move |id| start_guide(&c, id.as_str()));
    let c = ctx.clone();
    guide.on_step_entered(move || step_entered(&c));
    let c = ctx.clone();
    guide.on_event(move |name| raise(&c, name.as_str()));
    let c = ctx.clone();
    guide.on_poll(move || poll(&c));
    let c = ctx.clone();
    guide.on_perform(move |index| perform_step(&c, index));
    let c = ctx.clone();
    guide.on_perform_tick(move || perform_tick(&c));
    let c = ctx.clone();
    guide.on_launch_tick(move || evaluate_launch(&c));
    guide.on_show_me_where({
        let weak = ctx.ui.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                apply_stage(&ui);
            }
        }
    });
    let c = ctx.clone();
    guide.on_finished(move |id| tutorials::record_finished(&c, id.as_str()));
    let c = ctx.clone();
    guide.on_state_changed(move || schedule_save(&c));

    perform::wire(ui);
    tutorials::wire(ui, ctx);
}
