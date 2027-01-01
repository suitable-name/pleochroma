//! Off-UI-thread computation of the Tilt Performance dialog's full-axis (±90°, 1° step)
//! sweeps for all four `pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG` axes.
//!
//! A full 721-pose sweep took about 29.5 s in the 16-thread Linux optical-model-2 reference
//! run on a 12-tier rutile design. The matching one-thread run took about 252 s. The sweep
//! traces the three figures the dialog needs and skips fire and scintillation.
//!
//! - This work runs on one dedicated worker thread ([`sweep_worker`]), never the UI thread. The
//!   worker has a single pending slot, so a burst of edits never has more than one sweep running
//!   and one waiting, and a running sweep stops at its next pose batch once it is superseded.
//! - [`SweepLedger`] reuses the measured curves when the dialog reopens or a `changed`
//!   handler runs with the same inputs. `AxesCacheKey` keys on the
//!   fully resolved [`GemMaterial`], not its display name: a custom material can be edited
//!   (RI, birefringence, dispersion, ...) while a tier keeps its name, and a name-only key would
//!   show curves for a material the stone no longer has.
//! - The ledger's launch number abandons a stale in-flight sweep: a superseded sweep landing
//!   after the user changed material, orbited or reopened against other geometry would be a
//!   visible glitch. An input that cannot be measured (no solve, no geometry, a scene that
//!   does not capture) abandons the running and pending sweeps too ([`SweepState::withdraw`]),
//!   so an earlier sweep cannot land afterwards and mark the curves of another design fresh.
//! - `TiltModel.extra_axes_loading` shows for the whole sweep, and the status strip shows
//!   the share of the poses.
//!
//! All four axes are swept the same way, axis 0 included, through one code path, one cache key
//! and one launch number.
//!
//! The curves are scored under the tilt standard, never under the viewport's lighting, light
//! pose, head-shadow size or HDR map. So the curves of two designs compare, they equal the
//! library's stored curves for the same stone, and changing the view does not re-launch a sweep.
//! The cache key is therefore only the stone and its resolved material.
//!
//! The sweep honours frosting: the scene snapshot's `facet_finishes` (the frosted-girdle toggle
//! and the design's authored frosting, empty for a polished stone) go to the sweep as a
//! `FinishedStone` and into the cache key ([`stone_key`]), so the curves describe the frosted
//! stone the viewport draws and a frosting change re-launches them.

use crate::gui::messages::MessageKind;
use super::{
    extras::{self, SweepExtras},
    measurements::TiltMeasurements,
    tilt_hover_preview::HoverPreview,
};
#[cfg(test)]
use pleochroma::render_setup::find_material;
use crate::{
    ActivityModel, LibraryModel, MainWindow, TiltModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    settings::SettingsPersister,
};
use pleochroma::{
    color::metrics::{
        AxisProfile, FinishedStone, SweepProgress, WorkerSpawnError,
        evaluate_all_axes_profiles_stepped_finished_threaded,
    },
    geometry::{
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{materials::GemMaterial, raytracer::FacetFinish},
    render_setup::hash_geometry,
};
use pleochroma_solid::preview::StoneGeometryBuf;
use slint::{ComponentHandle, SharedString};
use std::{
    cell::Cell,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    sync::{Arc, Mutex, MutexGuard, atomic::AtomicU64},
    time::Duration,
};
use ledger::{AxesCacheKey, SweepLedger, Wanted, locked};
use sweep_worker::{SweepJob, SweepTicket, SweepWorker};

/// The identity of the stone a sweep describes: [`hash_geometry`] of its planes and tools,
/// extended by which facets are frosted when any are.
///
/// A polished stone (an empty finish list) keeps exactly the [`hash_geometry`] key it always
/// had; frosting a facet, or turning the frosted girdle on, changes the key, because a frosted
/// facet scatters light and so changes the curves.
#[must_use]
fn stone_key(geom: StoneGeometry<'_>, finishes: &[FacetFinish]) -> u64 {
    let geometry = hash_geometry(geom);
    if finishes.is_empty() {
        return geometry;
    }
    let mut hasher = DefaultHasher::new();
    geometry.hash(&mut hasher);
    finishes.len().hash(&mut hasher);
    for finish in finishes {
        (*finish == FacetFinish::Frosted).hash(&mut hasher);
    }
    hasher.finish()
}

/// One metric's curve for every `PROFILE_AZIMUTHS_DEG` axis, in axis order: four rows, each a
/// full 181-point ±90° profile.
pub(in crate::gui) type AxisCurveRows = Vec<[f32; 181]>;

/// How a sweep of the four axes ended.
#[derive(Debug)]
pub(in crate::gui) enum Swept {
    /// The four axes with their extras.
    Axes(Vec<AxisProfile>),
    /// A newer request stopped the sweep.
    Superseded,
    /// The system refused a worker thread; why.
    NotStarted(String),
}

/// The sweep's own answer as a [`Swept`].
fn swept(result: Result<Option<Vec<AxisProfile>>, WorkerSpawnError>) -> Swept {
    match result {
        Ok(Some(axes)) => Swept::Axes(axes),
        Ok(None) => Swept::Superseded,
        Err(error) => Swept::NotStarted(error.to_string()),
    }
}

/// Sweeps all four [`pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG`] axes, each a full
/// 181-point ±90° profile, returning the axes in order with their extras; [`split_axes`] gives
/// the `(brilliance, extinction, windowing)` rows of them.
///
/// `stone` carries the facet finishes of the stone on screen (the frosted-girdle toggle and the
/// design's authored frosting), so the curves describe the frosted stone the viewport shows.
/// Scored under the tilt standard, whatever the viewport shows.
///
/// A stone with no geometry has no measured curve: [`split_axes`] gives three empty row
/// sets, never the placeholder curves of the sweep.
///
/// `step` gets the progress before every pose and stops the sweep with `false`.
/// `Superseded` when it did; `NotStarted` when the system refused a worker thread.
pub(in crate::gui) fn sweep_all_axes_while(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Swept {
    // The sweep itself lives in `pleochroma::color::metrics` (the browser app's Worker
    // runs the same one).
    swept(evaluate_all_axes_profiles_stepped_finished_threaded(
        stone, material, None, step,
    ))
}

/// Splits the four measured axes into the dialog's three row sets; none when any axis was not
/// measured.
pub(in crate::gui) fn split_axes(
    axes: Vec<AxisProfile>,
) -> (AxisCurveRows, AxisCurveRows, AxisCurveRows) {
    if !axes.iter().all(|axis| axis.measured) {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let mut brilliance_rows: AxisCurveRows = Vec::with_capacity(axes.len());
    let mut extinction_rows: AxisCurveRows = Vec::with_capacity(axes.len());
    let mut windowing_rows: AxisCurveRows = Vec::with_capacity(axes.len());
    for axis in axes {
        brilliance_rows.push(axis.brilliance);
        extinction_rows.push(axis.extinction);
        windowing_rows.push(axis.windowing);
    }
    (brilliance_rows, extinction_rows, windowing_rows)
}

/// Handles a request for the curves: asks the ledger whether these inputs need a sweep, then
/// launches it on the worker and pushes its results back to the UI thread once done (a result
/// superseded by a newer request is dropped). `again` sweeps also when the curves on screen
/// describe the inputs already. The module doc has the full behaviour.
fn handle_request_tilt_profile_axes(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &SweepState,
    again: bool,
) {
    // Every claim of new planes with the dialog open comes through here.
    if let Some(hover) = &state.hover {
        hover.scene_moved();
    }
    ask_for_curves(
        ui,
        render_ctx,
        state,
        again,
        crate::gui::editor::finished_stone_then,
    );
}

/// What runs before a solve of the finished stone is waited for.
type WhileSolving = Box<dyn FnOnce(&MainWindow)>;
/// What gets the finished stone.
type WithStone = Box<dyn FnOnce(&MainWindow, crate::gui::editor::Finished)>;

/// Asks for the finished stone with `ask` ([`finished_stone_then`] in the app) and goes on with
/// its answer.
///
/// [`finished_stone_then`]: crate::gui::editor::finished_stone_then
fn ask_for_curves(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &SweepState,
    again: bool,
    ask: impl FnOnce(&MainWindow, &Arc<Mutex<RenderContext>>, WhileSolving, WithStone),
) {
    // The curves describe the FINISHED gem, whatever the Cut slider says: they are printed
    // on the tilt video, which shows the finished gem (`gui::editor::finished_stone`). Asked
    // for before the context is locked below -- it takes that lock itself. With the slider
    // cut back and no current solve in the editor's cache, the stone comes from the solve
    // worker and the rest of this request runs when it lands (never a solve on this
    // thread); the request is the same one, so the dedup keys below still apply.
    if !can_measure(ui, render_ctx) {
        state.withdraw(ui);
        return;
    }
    let render_ctx_later = Arc::clone(render_ctx);
    let state = state.clone();
    // The number of the wait that was shown; stays `None` when the stone is there at once.
    let waiting = Rc::new(Cell::new(None));
    let shown = Rc::clone(&waiting);
    let waiter = state.clone();
    ask(
        ui,
        render_ctx,
        Box::new(move |ui: &MainWindow| shown.set(Some(waiter.wait_for_solve(ui)))),
        Box::new(move |ui: &MainWindow, finished| {
            continue_request(
                ui,
                &render_ctx_later,
                &state,
                axes_step(finished),
                waiting.get(),
                again,
            );
        }),
    );
}

/// What the dialog does with the finished stone's outcome. `waiting` is the number of the wait
/// that [`SweepState::wait_for_solve`] showed, `None` when the stone was there at once.
fn continue_request(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &SweepState,
    step: AxesStep,
    waiting: Option<u64>,
    again: bool,
) {
    if waiting.is_some_and(|number| !state.lock().is_newest(number)) {
        return;
    }
    match step {
        AxesStep::Sweep(finished) => {
            request_axes_for_stone(ui, render_ctx, state, finished.as_ref(), again);
        }
        AxesStep::MarkStale { told } => {
            state.withdraw(ui);
            if let Some(told) = told {
                crate::gui::show_toast(ui, &told, MessageKind::Error);
            }
        }
        AxesStep::Skip => {
            let ended = end_of_skip(&state.lock(), waiting);
            if ended {
                ui.global::<TiltModel>().set_extra_axes_loading(false);
            }
        }
        AxesStep::Later => {
            let number = state.withdraw(ui);
            let weak = ui.as_weak();
            let render_ctx = Arc::clone(render_ctx);
            let state = state.clone();
            // In the next turn of the event loop no callback of the editor is running.
            slint::Timer::single_shot(Duration::ZERO, move || {
                let current = state.lock().is_newest(number);
                if current
                    && let Some(ui) = weak.upgrade()
                    && ui.global::<TiltModel>().get_dialog_open()
                {
                    handle_request_tilt_profile_axes(&ui, &render_ctx, &state, again);
                }
            });
        }
    }
}

/// Whether a solve that was skipped ends the wait with the number `waiting`: after a newer
/// request the dialog's state belongs to that one.
fn end_of_skip(ledger: &SweepLedger, waiting: Option<u64>) -> bool {
    waiting.is_some_and(|number| ledger.is_newest(number))
}

/// What a tilt-curve request does once the finished stone's outcome is known.
#[derive(Debug, PartialEq)]
enum AxesStep {
    /// Dedup against the last launch and sweep this stone (`None`: the render context
    /// already holds the finished stone).
    Sweep(Option<StoneGeometryBuf>),
    /// There is no finished stone to sweep (the design does not solve, or its solve could not
    /// start): the curves on screen may not describe the design, so say so. For a design that
    /// does not solve, the viewport's own banner tells the cutter why.
    MarkStale {
        /// The sentence still to be told: why the solve could not start.
        told: Option<String>,
    },
    /// The design changed while its stone was being solved, or the solve was displaced. The
    /// newer edit asks for its own sweep. If none follows, the wait ends here with the curves
    /// marked stale. The same for a window that is closing.
    Skip,
    /// The editor was busy: the request is repeated in the next turn of the event loop.
    Later,
}

/// The decision of [`handle_request_tilt_profile_axes`]' continuation, pure so it can be
/// tested without a window.
fn axes_step(finished: crate::gui::editor::Finished) -> AxesStep {
    use crate::gui::editor::Withheld;
    match finished {
        Ok(stone) => AxesStep::Sweep(stone),
        Err(
            Withheld::Stale
            | Withheld::Displaced
            | Withheld::ViewportMoved
            | Withheld::WindowClosed,
        ) => AxesStep::Skip,
        Err(Withheld::Busy) => AxesStep::Later,
        Err(Withheld::Unsolvable(_)) => AxesStep::MarkStale { told: None },
        Err(Withheld::NotStarted(sentence)) => AxesStep::MarkStale {
            told: Some(sentence),
        },
    }
}

/// The material the tilt sweep traces: the resolved one,
/// sized by the stone-size rule of the render's own override step
/// (`render_setup::material_for_stone`), so the curves are scored in the absorption the render
/// shows and a sized Emerald sweeps as dark as it renders. `None` when nothing resolves.
///
/// Test-only reference: the sweep itself traces the material that
/// `SceneSnapshot::capture_finished` resolved (the same override stack), and the test pins that
/// the two agree.
#[cfg(test)]
fn tilt_sweep_material(
    custom_materials: &[GemMaterial],
    material_override: Option<&GemMaterial>,
    material_name: &str,
    stone_width_mm: f32,
    planes: &[GpuFacetPlane],
) -> Option<GemMaterial> {
    let material = material_override
        .or_else(|| find_material(custom_materials, material_name))?
        .clone();
    Some(pleochroma::render_setup::material_for_stone(
        material,
        stone_width_mm,
        planes,
    ))
}

/// [`handle_request_tilt_profile_axes`]' second half: the dedup check and the sweep launch,
/// for the render context's stone with `finished` (the finished stone, when the Cut slider
/// has the design cut back) swapped in.
fn request_axes_for_stone(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &SweepState,
    finished: Option<&StoneGeometryBuf>,
    again: bool,
) {
    if !can_measure(ui, render_ctx) {
        state.withdraw(ui);
        return;
    }
    let scene =
        match crate::bridge::export_thread::SceneSnapshot::capture_finished(render_ctx, finished) {
            Ok(scene) => scene,
            Err(reason) => {
                // The curves on screen no longer describe this design, so say so instead of
                // dropping the request silently.
                tracing::warn!(%reason, "tilt curves: the scene could not be captured");
                state.withdraw(ui);
                return;
            }
        };
    if scene.active_planes.is_empty() {
        // No geometry: a sweep would return the neutral placeholders, which are not curves of
        // any stone, so the curves on screen are marked stale instead.
        state.withdraw(ui);
        return;
    }
    let planes = Arc::new(scene.active_planes);
    let tools = Arc::new(scene.tools);
    let facet_finishes = Arc::new(scene.facet_finishes);
    let material = scene.material;
    let key = measurement_key(&planes, &tools, &facet_finishes, &material);
    // Whether the curves on screen (the last sweep that FINISHED) describe these inputs.
    // Pushed also when nothing is launched below: a stale curve stays stale until a fresh
    // sweep lands. The further curves and the tilt to window are shown for the inputs they
    // were measured for, or not at all.
    let (stale_now, landed_extras) = {
        let ledger = state.lock();
        let outdated = !ledger.describes(&key);
        let extras = ledger
            .landed()
            .filter(|_| !outdated)
            .and_then(|landed| landed.extras.clone());
        drop(ledger);
        (outdated, extras)
    };
    ui.global::<TiltModel>().set_curves_stale(stale_now);
    publish_extras(ui, &state.ledger, landed_extras.as_ref());
    // Each guard ends with its statement: no window call runs under the ledger's lock.
    let wanted = state.lock().request(&key, again);
    let my_generation = match wanted {
        Wanted::OnScreen => {
            state.worker.cancel(ui);
            let model = ui.global::<TiltModel>();
            model.set_extra_axes_loading(false);
            model.set_curves_problem(SharedString::new());
            return;
        }
        Wanted::Running => return,
        Wanted::Launch(number) => number,
    };
    let newest = state.lock().newest();
    ui.global::<TiltModel>().set_extra_axes_loading(true);
    // Before the launch: a refused one writes the reason again.
    ui.global::<TiltModel>()
        .set_curves_problem(SharedString::new());
    // The strip shows the share of the poses, and a newer request stops the sweep.
    // The entry crosses through the Slint global because this
    // module is outside `gui::editor`'s module tree (`ui/models/activity.slint`).
    let activity_id = ui.global::<ActivityModel>().invoke_start_external(
        "tilt_curve".into(),
        "Computing tilt curves".into(),
        false,
    );
    let job = SweepJob {
        request: SweepRequest {
            planes,
            tools,
            finishes: facet_finishes,
            material,
            key,
        },
        ticket: SweepTicket {
            ui: ui.as_weak(),
            bookkeeping: SweepBookkeeping {
                ledger: Arc::clone(&state.ledger),
                newest,
                my_generation,
                activity_id,
            },
        },
    };
    if let Some((ticket, reason)) = state.worker.submit(ui, job) {
        ticket.show_failure(ui, &reason);
    }
}

/// The sweep bookkeeping of one dialog, shared by its callbacks.
#[derive(Clone)]
struct SweepState {
    /// Which sweep is under way and which one is on screen. Behind a mutex because a landing
    /// travels through the event loop.
    ledger: Arc<Mutex<SweepLedger>>,
    worker: Arc<SweepWorker>,
    /// The hover pictures of the same dialog, which follow the stone with the curves.
    hover: Option<Rc<HoverPreview>>,
}

impl SweepState {
    fn new() -> Self {
        Self::with_worker(SweepWorker::new())
    }

    fn with_worker(worker: SweepWorker) -> Self {
        Self {
            ledger: Arc::default(),
            worker: Arc::new(worker),
            hover: None,
        }
    }

    fn lock(&self) -> MutexGuard<'_, SweepLedger> {
        locked(&self.ledger)
    }

    /// An input that cannot be measured: every launched sweep is abandoned (it stops at its
    /// next batch and lands nowhere), and the curves on screen no longer describe the design,
    /// so say so, take down the further curves and the tilt to window, and stop the loading
    /// indicator of the abandoned sweep (which no longer lands to stop it). Returns the number
    /// of the withdrawal.
    fn withdraw(&self, ui: &MainWindow) -> u64 {
        let number = self.cancel_pending(ui);
        let model = ui.global::<TiltModel>();
        model.set_extra_axes_loading(false);
        model.set_curves_stale(true);
        model.set_curves_problem(SharedString::new());
        publish_extras(ui, &self.ledger, None);
        number
    }

    fn cancel_pending(&self, ui: &MainWindow) -> u64 {
        let number = self.lock().withdraw();
        self.worker.cancel(ui);
        number
    }

    /// Shows that the curves wait for the finished stone: they are stale and the dialog is
    /// loading. Returns the number of the wait.
    fn wait_for_solve(&self, ui: &MainWindow) -> u64 {
        let number = self.withdraw(ui);
        ui.global::<TiltModel>().set_extra_axes_loading(true);
        number
    }
}

/// Writes `wanted` into the window's model unless the model holds it already.
fn publish_extras(
    ui: &MainWindow,
    ledger: &Mutex<SweepLedger>,
    wanted: Option<&Arc<SweepExtras>>,
) {
    let changed = locked(ledger).show(wanted.cloned());
    if changed {
        extras::publish(ui, wanted.map(Arc::as_ref));
    }
}

/// The per-sweep inputs of a [`SweepJob`]; see [`SweepBookkeeping`] for the rest.
struct SweepRequest {
    planes: Arc<Vec<GpuFacetPlane>>,
    /// The concave tools cut out of `planes`; empty for a planar stone.
    tools: Arc<Vec<ToolPrimitive>>,
    /// The per-facet finishes of the stone on screen; empty when no facet is frosted.
    finishes: Arc<Vec<FacetFinish>>,
    material: GemMaterial,
    /// The exact [`AxesCacheKey`] this sweep was launched for, which the ledger keeps once the
    /// sweep lands.
    key: AxesCacheKey,
}

/// The ledger, launch number and activity a [`SweepJob`] needs beyond the sweep's own
/// inputs -- see [`SweepRequest`].
#[derive(Clone)]
struct SweepBookkeeping {
    ledger: Arc<Mutex<SweepLedger>>,
    /// The number of the newest launch or withdrawal, shared with the ledger.
    newest: Arc<AtomicU64>,
    my_generation: u64,
    /// The [`crate::ActivityModel`] id [`request_axes_for_stone`]
    /// registered for this sweep via `invoke_start_external` -- finished here
    /// regardless of whether the result is applied or dropped as stale (an
    /// abandoned sweep's own activity must not linger in the status strip
    /// forever).
    activity_id: i32,
}

/// Wires the callbacks of `TiltModel` that sweep, recompute and copy the tilt curves.
pub(in crate::gui) fn setup_tilt_profile_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    hover: &Rc<HoverPreview>,
) {
    // The dialog's callbacks share one ledger and worker, released with the window.
    let state = SweepState {
        hover: Some(Rc::clone(hover)),
        ..SweepState::new()
    };
    wire_requests(ui, render_ctx, &state);
    wire_close(ui, &state);

    // The words of the dialog's Tilt to Window badge, shared with the browser's dialog.
    ui.global::<TiltModel>()
        .on_tilt_to_window_text(extras::badge_text);

    // The tilt-video export's own wiring is registered from here rather than
    // `build_main_window` directly, piggy-backing on the fact that
    // `setup_tilt_profile_callback` is already invoked once from there at
    // startup -- see `video_export`'s own module doc comment.
    setup_copy_measurements(ui, render_ctx);
    super::video_export::setup_video_export_callback(ui, render_ctx, settings_store);
}

fn wire_close(ui: &MainWindow, state: &SweepState) {
    let weak = ui.as_weak();
    let state = state.clone();
    ui.global::<TiltModel>().on_cancel_sweep(move || {
        if let Some(ui) = weak.upgrade() {
            state.cancel_pending(&ui);
            ui.global::<TiltModel>().set_extra_axes_loading(false);
        }
    });
}

/// Connects the two requests for the curves: the normal one, and Recompute, which sweeps also
/// when nothing changed.
fn wire_requests(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>, state: &SweepState) {
    let weak = ui.as_weak();
    let context = Arc::clone(render_ctx);
    let own = state.clone();
    ui.global::<TiltModel>()
        .on_request_tilt_profile_axes(move || {
            if let Some(ui) = weak.upgrade() {
                handle_request_tilt_profile_axes(&ui, &context, &own, false);
            }
        });
    let weak = ui.as_weak();
    let context = Arc::clone(render_ctx);
    let own = state.clone();
    ui.global::<TiltModel>().on_recompute_curves(move || {
        if let Some(ui) = weak.upgrade() {
            handle_request_tilt_profile_axes(&ui, &context, &own, true);
        }
    });
}

fn measurement_key(
    planes: &[GpuFacetPlane],
    tools: &[ToolPrimitive],
    finishes: &[FacetFinish],
    material: &GemMaterial,
) -> AxesCacheKey {
    AxesCacheKey {
        material: material.clone(),
        planes_hash: stone_key(StoneGeometry { planes, tools }, finishes),
    }
}

fn can_measure(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) -> bool {
    let model = ui.global::<LibraryModel>();
    if model.get_requested_entry_id() != model.get_selected_entry_id() {
        return false;
    }
    let ctx = RenderContext::lock(render_ctx);
    match ctx.planes_owner {
        PlanesOwner::Builtin => false,
        PlanesOwner::Catalogue { entry_id } => {
            model.get_detail_geometry_measured()
                && i64::from(model.get_selected_entry_id()) == entry_id
        }
        _ => true,
    }
}

struct InstalledMeasurements {
    owner: slint::Weak<MainWindow>,
    key: AxesCacheKey,
    measurements: TiltMeasurements,
}

crate::gui::window_local::window_local! {
    static MEASUREMENTS: Vec<InstalledMeasurements>, holds: |_| false;
}

fn store_measurements(ui: &MainWindow, key: AxesCacheKey, measurements: TiltMeasurements) {
    MEASUREMENTS.with_mut(|cache| {
        cache.retain(|entry| {
            entry
                .owner
                .upgrade()
                .is_some_and(|owner| !std::ptr::eq(owner.window(), ui.window()))
        });
        cache.push(InstalledMeasurements {
            owner: ui.as_weak(),
            key,
            measurements,
        });
    });
}

/// Resolves the current finished scene again. A curve's shape or a model's row count alone
/// cannot identify which design, material and finishes the values describe.
///
/// The curves on screen are accepted only when the sweep that produced them was measured for
/// exactly this scene (stone, material and finishes); rows left from another design, or a sweep
/// still running, give `None`.
pub(in crate::gui) fn current_measurements(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    finished: Option<&StoneGeometryBuf>,
) -> Option<TiltMeasurements> {
    if !can_measure(ui, render_ctx) {
        return None;
    }
    let scene =
        crate::bridge::export_thread::SceneSnapshot::capture_finished(render_ctx, finished).ok()?;
    let key = measurement_key(
        &scene.active_planes,
        &scene.tools,
        &scene.facet_finishes,
        &scene.material,
    );
    MEASUREMENTS.with(|cache| {
        let own = cache.iter().filter(|entry| {
            entry
                .owner
                .upgrade()
                .is_some_and(|owner| std::ptr::eq(owner.window(), ui.window()))
        });
        measurements_for_key(own.map(|entry| (&entry.key, &entry.measurements)), &key)
    })
}

/// The installed measurements that describe exactly `key` (the current stone and material), or
/// none: a sweep of another design, material or finish is never offered as the current data.
fn measurements_for_key<'a>(
    mut installed: impl Iterator<Item = (&'a AxesCacheKey, &'a TiltMeasurements)>,
    key: &AxesCacheKey,
) -> Option<TiltMeasurements> {
    installed
        .find(|(installed_key, _)| *installed_key == key)
        .map(|(_, measurements)| measurements.clone())
}

/// What to do when the finished-stone request for Copy Curve Data answers.
pub(in crate::gui) enum CurveDataCopy {
    Copy(TiltMeasurements),
    Tell(String),
    Silent,
}

/// Decide what to copy or say, looking up measurements only after the stone is ready.
pub(in crate::gui) fn curve_data_copy(
    finished: &crate::gui::editor::Finished,
    lookup: impl FnOnce(Option<&StoneGeometryBuf>) -> Option<TiltMeasurements>,
) -> CurveDataCopy {
    use crate::gui::editor::{Refused, Withheld};
    match finished {
        Ok(stone) => lookup(stone.as_ref()).map_or_else(
            || CurveDataCopy::Tell("Current measured tilt data is unavailable.".to_owned()),
            CurveDataCopy::Copy,
        ),
        Err(Withheld::WindowClosed) => CurveDataCopy::Silent,
        Err(withheld) => CurveDataCopy::Tell(withheld.message(Refused::CopyCurves)),
    }
}

fn setup_copy_measurements(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let weak = ui.as_weak();
    let context = Arc::clone(render_ctx);
    ui.global::<TiltModel>().on_copy_curve_data(move || {
        let Some(ui) = weak.upgrade() else { return };
        let later = Arc::clone(&context);
        crate::gui::editor::finished_stone_then(
            &ui,
            &context,
            |_| {},
            move |ui, finished| {
                let action =
                    curve_data_copy(&finished, |stone| current_measurements(ui, &later, stone));
                match action {
                    CurveDataCopy::Copy(measurements) => {
                        let (csv, summary) = measurements.csv();
                        crate::gui::library::clipboard::copy_to_clipboard_with_toast(
                            ui,
                            csv,
                            summary.to_owned(),
                        );
                    }
                    CurveDataCopy::Tell(sentence) => {
                        crate::gui::show_toast(ui, &sentence, MessageKind::Info);
                    }
                    CurveDataCopy::Silent => {}
                }
            },
        );
    });
}

mod ledger;
mod sweep_worker;

#[cfg(test)]
pub(super) mod bench;
#[cfg(test)]
mod dialog_tests;
#[cfg(test)]
mod tests;
