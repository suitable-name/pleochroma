//! The Rough Planner window: created on the first open, hidden (never destroyed) when
//! it is closed so its results and model survive, and destroyed together with the main
//! window.

use self::fit::fit_on_first_show;
use super::{
    axis,
    counts::{is_remote, refresh_counts, refresh_counts_if_filter_changed, sync_remote_message},
    editing, editor_link,
    exclusions::{self, ExclusionWorker},
    format::to_i32,
    inputs::material_choices,
    legend, library_link, run, saved,
    session::Session,
    settle,
    shape_worker::ShapeWorker,
    steps, view,
};
use crate::{
    MainWindow, RoughPlanModel, RoughPlanResult, RoughPlannerWindow, RoughStoneRow,
    bridge::library::source::LibrarySource,
    gui::{
        long_jobs::JobTicket,
        messages::{self, MessageKind},
        show_toast,
        tutorial_events::raise,
        window_close::Risk,
        window_front,
    },
};
use pleochroma_cut_core::crystal_axis::ColorPresetMemo;
use pleochroma_editor::{
    guide::viewing_events::ROUGH_PLANNER_OPENED,
    rough_planner::{
        cut_faces::{corner_names, edge_names},
        inputs::{DEFAULT_MATERIAL, MaterialChoice, built_in_choices},
    },
};
use pleochroma_vault::db::sqlite::Database;
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
};
use tracing::warn;

mod fit;

/// Everything the planner window's callbacks reach on the UI thread.
pub(super) struct Host {
    /// The window itself.
    pub(super) window: RoughPlannerWindow,
    pub(super) owner: Arc<()>,
    /// Whether the window was fitted to its monitor, which happens once, on the first show.
    size_fitted: Cell<bool>,
    /// The main window (library links and the filter snapshot need it).
    pub(super) main: Weak<MainWindow>,
    /// The catalogue database.
    pub(super) db: Arc<Mutex<Database>>,
    /// The active library source.
    pub(super) source: Arc<Mutex<LibrarySource>>,
    /// The edited model, its history, the results and the selection.
    pub(super) session: Rc<RefCell<Session>>,
    /// The live model evaluation.
    pub(super) shape: ShapeWorker,
    /// The reads and writes of the designs excluded from the planner, off the UI thread.
    pub(super) exclusions: ExclusionWorker,
    /// The stone rows of the selected result, updated in place: a refresh must not replace the
    /// model while the cutter is typing a Reason in one of its rows.
    pub(super) stone_rows: Rc<VecModel<RoughStoneRow>>,
    /// The result rows, updated in place for the same reason: replacing the model would rebuild
    /// every result card and drop the focus and draft of the stone Reason field.
    pub(super) result_rows: Rc<VecModel<RoughPlanResult>>,
    /// The color-named presets the rule editor and the stone rows share.
    pub(super) color_presets: ColorPresetMemo,
    /// The running plan in the main window's list of long jobs.
    pub(super) plan_ticket: RefCell<Option<JobTicket>>,
}

crate::gui::window_local::window_local! {
    /// The one planner window of the app session, once it was opened.
    static PLANNER: Option<Rc<Host>>, holds: Option::is_some;
}

/// Deliver an asynchronous result only to the host that started the work.
pub(super) fn on_owner(owner: &Arc<()>, finish: impl FnOnce(&Rc<Host>)) {
    on_host(|host| {
        if Arc::ptr_eq(owner, &host.owner) {
            finish(host);
        }
    });
}

/// Runs `f` with the planner host, or returns `None` when the window does not exist
/// (never opened, or already closed with the main window). The host is cloned out first,
/// so `f` may call `with_host` again.
pub(super) fn with_host<R>(f: impl FnOnce(&Rc<Host>) -> R) -> Option<R> {
    let host = PLANNER.with(Clone::clone)?;
    Some(f(&host))
}

/// The planner window when it was created (it may be hidden). UI harness only.
#[cfg(feature = "ui-harness")]
pub fn harness_window() -> Option<RoughPlannerWindow> {
    with_host(|host| host.window.clone_strong())
}

/// [`with_host`] for callbacks that have nothing to return.
pub(super) fn on_host(f: impl FnOnce(&Rc<Host>)) {
    let _ = with_host(f);
}

/// [`on_host`] for the callbacks that edit the model: they are ignored while a plan runs,
/// because the plan works on a snapshot and the window must keep showing the model it
/// is planning.
pub(super) fn on_idle_host(f: impl FnOnce(&Rc<Host>)) {
    on_host(|host| {
        if !host.window.global::<RoughPlanModel>().get_running() {
            f(host);
        }
    });
}

/// Answers something the cutter pressed in the planner: in the planner while it is open,
/// else in the window he works in now.
pub(super) fn answer(host: &Host, text: &str, kind: MessageKind) {
    if host.window.window().is_visible() {
        messages::tell_in(&host.window, text, kind);
    } else if let Some(main) = host.main.upgrade() {
        show_toast(&main, text, kind);
    }
}

/// The drop-down model of `names`: one `SharedString` per entry.
fn options_model(names: Vec<String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        names
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// The index to select in `choices`: the material called `previous` when it is still
/// listed, else the default material, else the first.
#[must_use]
fn selected_material_index(choices: &[MaterialChoice], previous: Option<&str>) -> usize {
    previous
        .and_then(|name| choices.iter().position(|c| c.name == name))
        .or_else(|| choices.iter().position(|c| c.name == DEFAULT_MATERIAL))
        .unwrap_or(0)
}

/// Shows `choices` as the material list, keeping the material picked before when it
/// still exists.
pub(super) fn apply_choices(host: &Rc<Host>, choices: Vec<MaterialChoice>) {
    let model = host.window.global::<RoughPlanModel>();
    let previous = usize::try_from(model.get_material_index())
        .ok()
        .and_then(|i| host.session.borrow().choices.get(i).map(|c| c.name.clone()));
    let index = selected_material_index(&choices, previous.as_deref());
    let labels: Vec<SharedString> = choices
        .iter()
        .map(|c| format!("{} (SG {:.2})", c.name, c.specific_gravity).into())
        .collect();
    model.set_materials(ModelRc::new(VecModel::from(labels)));
    model.set_material_index(to_i32(index));
    host.session.borrow_mut().choices = choices;
    steps::refresh(host);
}

/// Replaces the material list and re-evaluates the model for the selected material.
fn merge_choices(host: &Rc<Host>, choices: Vec<MaterialChoice>) {
    apply_choices(host, choices);
    editing::readout_inputs_changed(host);
}

/// The catalogue's own materials arrived from the background read: they are shown now unless
/// nothing changed, or kept until the running plan ends.
fn choices_arrived(host: &Rc<Host>, choices: Vec<MaterialChoice>) {
    let running = host.window.global::<RoughPlanModel>().get_running();
    let shown = host
        .session
        .borrow_mut()
        .materials_arrived(running, choices);
    if let Some(choices) = shown {
        merge_choices(host, choices);
    }
}

/// A run ended: takes in the material list that waited for it, and counts a library filter
/// that changed during the run (no count is asked for while a plan runs).
pub(super) fn run_over(host: &Rc<Host>) {
    let waiting = host.session.borrow_mut().take_waiting_choices();
    if let Some(choices) = waiting {
        merge_choices(host, choices);
    }
    recount_on_filter_change(host);
}

/// Reads the catalogue materials on a thread of their own (the database lock may be held
/// by a long search) and merges them into the list when they are in.
fn load_catalogue_materials(host: &Rc<Host>) {
    let db = Arc::clone(&host.db);
    let owner = host.owner.clone();
    crate::gui::background::run_in_background(
        "rough-materials",
        &host.window,
        move || material_choices(&db),
        move |_window, answer| {
            on_owner(&owner, |host| match answer {
                Ok(choices) => choices_arrived(host, choices),
                Err(lost) => saved::show_error(
                    host,
                    &lost.sentence("The materials of the library could not be read"),
                ),
            });
        },
    );
}

/// Fills the material list: the built-in materials at once (on the first open), then the
/// catalogue's from a background read, so the UI thread never waits on the database.
fn fill_materials(host: &Rc<Host>) {
    if host.session.borrow().choices.is_empty() {
        apply_choices(host, built_in_choices());
    }
    load_catalogue_materials(host);
}

/// Pushes whether library links work: they do not for a remote library, which also shows
/// the "switch to the local library" line (and takes it away again for a local one).
fn push_links_enabled(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    let remote = is_remote(&host.source);
    model.set_links_enabled(!remote);
    sync_remote_message(&model, remote);
}

/// Asks for fresh design counts for the current library filter (unless a plan runs).
fn recount(host: &Rc<Host>) {
    if host.window.global::<RoughPlanModel>().get_running() {
        return;
    }
    if let Some(main) = host.main.upgrade() {
        refresh_counts(&main, host);
    }
}

/// The library source was switched (local or remote): the window's library links and
/// design counts follow. Does nothing while the planner window has never been opened.
/// Called from `gui::library::remote` when the source changes.
pub(in crate::gui) fn refresh_links_enabled() {
    on_host(|host| {
        push_links_enabled(host);
        recount(host);
    });
}

/// Fresh counts when the library filter changed since they were asked for, while the window
/// is showing.
pub(super) fn recount_on_filter_change(host: &Rc<Host>) {
    if !host.window.window().is_visible() {
        return;
    }
    if let Some(main) = host.main.upgrade() {
        refresh_counts_if_filter_changed(&main, host);
    }
}

/// What opening (or re-opening) the window refreshes: the library links, and, unless a
/// plan is running, the material list, the designs excluded from the planner and the two
/// design counts (which leave those out and read the marks themselves). The material list
/// and the exclusions are read on threads of their own; the window shows them when they
/// arrive, so opening never waits for the library database.
fn refresh_on_open(main: &MainWindow, host: &Rc<Host>) {
    push_links_enabled(host);
    if host.window.global::<RoughPlanModel>().get_running() {
        return;
    }
    fill_materials(host);
    exclusions::reload(host);
    refresh_counts(main, host);
    editing::readout_inputs_changed(host);
}

/// Creates the window and wires every callback once.
fn create_host(
    main: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    color_presets: &ColorPresetMemo,
) -> Option<Rc<Host>> {
    let window = match RoughPlannerWindow::new() {
        Ok(window) => window,
        Err(error) => {
            warn!("Could not create the rough planner window: {error}");
            return None;
        }
    };
    crate::gui::keyboard_home::watch(&window);
    crate::gui::messages::install(&window);
    crate::gui::help::wire_help_buttons(&window, &main.as_weak());
    // Follows the high-contrast preference, from the first show on.
    crate::gui::preferences::bind_window_theme(&window);
    let host = Rc::new(Host {
        shape: ShapeWorker::new(window.as_weak()),
        exclusions: ExclusionWorker::new(window.as_weak(), Arc::clone(db)),
        window,
        owner: Arc::new(()),
        size_fitted: Cell::new(false),
        main: main.as_weak(),
        db: Arc::clone(db),
        source: Arc::clone(source),
        session: Rc::new(RefCell::new(Session::default())),
        stone_rows: Rc::new(VecModel::default()),
        result_rows: Rc::new(VecModel::default()),
        color_presets: color_presets.clone(),
        plan_ticket: RefCell::new(None),
    });
    push_links_enabled(&host);
    wire_kept_close(&host.window);
    let model = host.window.global::<RoughPlanModel>();
    model.set_stone_rows(ModelRc::new(Rc::clone(&host.stone_rows)));
    model.set_results(ModelRc::new(Rc::clone(&host.result_rows)));
    fill_stored_inputs(&host.window);
    model.set_edge_options(options_model(edge_names()));
    model.set_corner_options(options_model(corner_names()));
    editing::setup_edit_callbacks(&host);
    axis::setup(&host);
    settle::setup(&host);
    super::colour_link::setup(&host);
    view::setup_view_callbacks(&host);
    view::wire_scan_and_view(&host);
    legend::setup(&host);
    run::setup_run_callbacks(&host);
    saved::setup_saved_callbacks(&host);
    library_link::setup_link_callbacks(&host);
    editor_link::setup_editor_link_callbacks(&host);
    exclusions::setup_callbacks(&host);
    steps::wire(&host);
    PLANNER.set(Some(Rc::clone(&host)));
    Some(host)
}

/// The one input of the window that is stored; the others start with the defaults of the model.
fn fill_stored_inputs(window: &RoughPlannerWindow) {
    window
        .global::<RoughPlanModel>()
        .set_time_limit_secs(crate::plan_limit::stored_limit_secs().to_string().into());
}

/// The planner over `db` with every callback registered and its window not shown, for unit tests.
/// Call it inside `on_ui_thread` and keep the main window: the host holds it weakly.
#[cfg(test)]
pub(super) fn host_for_test(db: &Arc<Mutex<Database>>) -> (MainWindow, Rc<Host>) {
    let main = MainWindow::new().expect("the main window is built");
    messages::install(&main);
    let source = Arc::new(Mutex::new(LibrarySource::Local));
    let host =
        create_host(&main, db, &source, &ColorPresetMemo::default()).expect("the planner is built");
    (main, host)
}

/// Opens the planner window: creates it on the first call, otherwise shows and raises
/// the existing one with everything it held.
pub(in crate::gui) fn open_planner(
    main: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    color_presets: &ColorPresetMemo,
) {
    let held = with_host(Rc::clone);
    let Some(host) = held.or_else(|| create_host(main, db, source, color_presets)) else {
        show_toast(
            main,
            "Could not open the Rough Planner window.",
            MessageKind::Error,
        );
        return;
    };
    refresh_on_open(main, &host);
    if let Err(error) = window_front::show_in_front(&host.window) {
        warn!("Could not show the rough planner window: {error}");
        show_toast(
            main,
            "Could not open the Rough Planner window.",
            MessageKind::Error,
        );
        return;
    }
    fit_on_first_show(&host);
    steps::refresh(&host);
    // The 3D view's size: its own change notifications miss the size of the first layout.
    view::sync_view_size(&host);
    // A tutorial step may wait for the planner to open.
    raise(main, ROUGH_PLANNER_OPENED);
}

/// The sentence naming the planner work that closing the application would lose, given
/// how many results are unsaved (zero when none, or when the shown results are saved)
/// and whether a plan is running. Empty when nothing would be lost.
fn risk_message(unsaved_results: usize, plan_running: bool) -> Vec<Risk> {
    let mut risks = Vec::new();
    if unsaved_results > 0 {
        let noun = if unsaved_results == 1 {
            "layout"
        } else {
            "layouts"
        };
        risks.push(Risk::Unsaved(format!(
            "The Rough Planner has {unsaved_results} unsaved {noun}."
        )));
    }
    if plan_running {
        risks.push(Risk::Running("A rough plan is still running.".to_owned()));
    }
    risks
}

/// What closing the main window would lose in the planner: an entry when the results on
/// screen were never saved, a plan is still running, the color wizard holds a fit that was not
/// accepted or the camera rig window has unsaved changes. Empty when nothing is at risk.
/// Closing the planner window itself only hides it, so this is only asked when the whole
/// application closes.
pub(in crate::gui) fn planner_work_at_risk() -> Vec<Risk> {
    let mut risks = with_host(|host| {
        // A session that is being written to right now cannot be read; it then counts as
        // holding no results, and a running plan is still reported.
        let unsaved = host.session.try_borrow().map_or(0, |session| {
            if session.run.results_unsaved {
                session.run.shown.layouts.len()
            } else {
                0
            }
        });
        let running = host.window.global::<RoughPlanModel>().get_running();
        risk_message(unsaved, running)
    })
    .unwrap_or_default();
    // The color wizard belongs to the planner: a fit that was not accepted is lost with it.
    risks.extend(crate::gui::rough_colour::wizard::host::work_at_risk());
    risks.extend(super::locate::rig_work_at_risk().map(Risk::Unsaved));
    risks
}

/// Whether the Rough Planner's rough has a Crystal Axis: `None` until the planner was opened
/// in this session, else whether its orientation is set.
pub(in crate::gui) fn rough_axis_known() -> Option<bool> {
    with_host(|host| {
        host.session
            .try_borrow()
            .ok()
            .map(|session| session.history.model.orientation.is_some())
    })
    .flatten()
}

/// Settles typed fields before a kept close. Refused text stays marked for the next open.
fn settle_before_hide() {
    on_host(|host| {
        let _ = settle::settle_typed(host);
    });
}

/// Escape and the title bar hide the window while retaining the host and session.
fn wire_kept_close(window: &RoughPlannerWindow) {
    let weak = window.as_weak();
    window.on_close_window(move || {
        settle_before_hide();
        if let Some(window) = weak.upgrade() {
            window_front::hide_kept(&window);
        }
    });
    let weak = window.as_weak();
    window.window().on_close_requested(move || {
        settle_before_hide();
        if let Some(window) = weak.upgrade() {
            crate::gui::keyboard_home::hidden(&window);
        }
        CloseRequestResponse::HideWindow
    });
}

/// Closes the planner window for good: asks a running plan to stop and drops the host.
/// Called wherever the main window hides, so the planner never outlives it. The locate and
/// rig windows and the color wizard go with it, also when the planner host was already
/// released: each holds its own library handle and window.
pub(in crate::gui) fn close_planner_window() {
    // The registration holds the library handle, also when the host is already gone.
    view::release_meshes();
    let host = PLANNER.take();
    if let Some(host) = &host {
        if let Some(flag) = &host.session.borrow().cancel {
            flag.store(true, Ordering::Relaxed);
        }
        let _ = host.window.hide();
    }
    // The locate and rig windows belong to the planner and go with it.
    super::locate::close_windows();
    super::colour_link::close();
    drop(host);
}

#[cfg(test)]
mod keyboard_tests;

#[cfg(test)]
mod tests;
