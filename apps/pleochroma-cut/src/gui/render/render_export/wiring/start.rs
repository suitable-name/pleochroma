//! Start Export: claim the dialog, read it once, then the export folder, the HDR maps and the
//! finished stone, and start the queue. Each of the waits ends without a word when the press
//! was cancelled meanwhile.

use super::{design_naming, fan_out, resolve_export_dir_then};
use super::super::{
    claim::{self, DialogClaim, Preparing},
    map_files::{self, MapFiles},
    preset_maps,
    queue::{ExportJob, ExportQueue, apply_export_bounce_cap, begin_queue},
    request::{StillArgs, StillRequest},
    stone_measures::{StoneMeasures, Wanted, measure_then},
};
use crate::{
    ExportModel, ExportRunModel, MainWindow,
    bridge::{
        export_thread::{ExportParams, RemoteSelection, SceneSnapshot},
        render_thread::{DesignNames, RenderContext},
    },
    gui::{
        editor::Finished, live_view_hold::LiveViewHold, picture_timeline::PictureTimeline,
        render::output_defaults,
    },
    settings::SettingsPersister,
};
use pleochroma::{
    color::ColorSpace,
    renderer::{accel::PathCacheSettings, adaptive::AdaptiveSettings},
};
use pleochroma_solid::preview::StoneGeometryBuf;
use slint::ComponentHandle;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// The app's handles a started export needs.
#[derive(Clone)]
pub(super) struct StartDeps {
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    pub(super) settings_store: Arc<SettingsPersister>,
    /// The live mesh bounding radius `apply_preset_to_scene` clamps each fanned-out preset's
    /// camera distance against.
    pub(super) mesh_bounding_radius: Arc<Mutex<f64>>,
}

/// One press of Start Export on its way to the queue.
struct StartRun {
    deps: StartDeps,
    request: StillRequest,
    claim: DialogClaim,
    /// What the disk said about the maps, once it was asked.
    files: MapFiles,
}

/// What the click does: claims the dialog, reads it and asks for the export folder.
pub(super) fn start(ui: &MainWindow, deps: &StartDeps, args: StillArgs) {
    // One export at a time (the dialog's Start is disabled too; this covers Enter and a start
    // racing a queue job).
    let claim = match DialogClaim::take(ui, Preparing::Start) {
        Ok(claim) => claim,
        Err(refusal) => {
            refusal.show(ui);
            return;
        }
    };
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let request = match StillRequest::read(ui, &deps.settings_store, args) {
        Ok(request) => request,
        Err(message) => {
            claim::refuse(ui, &message);
            return;
        }
    };
    let run = StartRun {
        deps: deps.clone(),
        request,
        claim,
        files: MapFiles::default(),
    };
    resolve_export_dir_then(ui, &deps.settings_store, move |ui, dir| {
        folder_chosen(ui, run, dir);
    });
}

fn folder_chosen(ui: &MainWindow, run: StartRun, dir: Option<PathBuf>) {
    if !run.claim.still_wanted() {
        return;
    }
    let Some(export_dir) = dir else {
        let model = ui.global::<ExportModel>();
        model.set_has_error(false);
        model.set_status_message("Export cancelled.".into());
        return;
    };
    // A wheel nudge may be waiting.
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    // "Last used": the dialog opens with these values next time. The transfer only counts when
    // this run sends work to the remote.
    output_defaults::remember_still(ui, &run.deps.settings_store, run.request.uses_remote());
    let presets = run.request.presets.clone();
    map_files::look_then(ui, &presets, move |ui, files| {
        maps_checked(ui, run, export_dir, files);
    });
}

fn maps_checked(
    ui: &MainWindow,
    mut run: StartRun,
    export_dir: PathBuf,
    files: Result<MapFiles, String>,
) {
    if !run.claim.still_wanted() {
        return;
    }
    run.files = match files {
        Ok(files) => files,
        Err(message) => {
            claim::refuse(ui, &message);
            return;
        }
    };
    // An export always renders the FINISHED gem: the viewport follows the Cut slider, but a
    // file that leaves the program must not be a half-cut stone, so the editor's whole design
    // is swapped in whenever the slider has it cut back (see `gui::editor::finished_stone`).
    // Without a current solve that stone is solved on the editor's solve worker and the export
    // starts when it lands.
    let render_ctx = Arc::clone(&run.deps.render_ctx);
    crate::gui::editor::finished_stone_then(
        ui,
        &render_ctx,
        |ui| {
            ui.global::<ExportModel>().set_has_error(false);
            ui.global::<ExportModel>()
                .set_status_message("Preparing the finished stone...".into());
        },
        move |ui, finished| stone_ready(ui, run, export_dir, finished),
    );
}

/// What is captured of the finished stone before it is measured.
struct ReadyStone {
    base_scene: SceneSnapshot,
    names: DesignNames,
    export_dir: PathBuf,
    files: MapFiles,
}

fn stone_ready(ui: &MainWindow, mut run: StartRun, export_dir: PathBuf, finished: Finished) {
    if !run.claim.still_wanted() {
        return;
    }
    // A design that does not solve, or changed while its stone was prepared, leaves the half-cut
    // stone in the render context, which must never be exported in its place.
    let captured = finished
        .map_err(|withheld| withheld.message(crate::gui::editor::Refused::Export))
        .and_then(|finished| {
            capture_stone(&run.deps.render_ctx, &run.request, finished.as_ref())
        });
    let base_scene = match captured {
        Ok(scene) => scene,
        Err(message) => {
            claim::refuse(ui, &message);
            return;
        }
    };
    // The scene and the names are taken now, so an edit made while the stone is measured
    // changes nothing.
    let ready = ReadyStone {
        names: design_naming(ui, &run.deps.render_ctx),
        base_scene,
        export_dir,
        files: std::mem::take(&mut run.files),
    };
    let wanted = Wanted::of(&run.request.presets);
    let stone = ready.base_scene.clone();
    measure_then(ui, &stone, wanted, move |ui, measures| {
        stone_measured(ui, run, ready, measures);
    });
}

fn stone_measured(
    ui: &MainWindow,
    run: StartRun,
    ready: ReadyStone,
    measures: Result<StoneMeasures, String>,
) {
    if !run.claim.still_wanted() {
        return;
    }
    let StartRun {
        deps,
        request,
        claim,
        ..
    } = run;
    let started =
        measures.and_then(|measures| export_pictures(ui, deps, request, ready, &measures));
    if let Err(message) = started {
        claim::refuse(ui, &message);
    }
    // Only now: the queue is marked as running, so the dialog never unlocks in between.
    drop(claim);
}

/// Captures the scene of the export. `finished` is the stone (`None` when the render context
/// already holds it).
fn capture_stone(
    render_ctx: &Arc<Mutex<RenderContext>>,
    request: &StillRequest,
    finished: Option<&StoneGeometryBuf>,
) -> Result<SceneSnapshot, String> {
    // The export's own bounce cap (already validated), not the live viewport's. The capture
    // refuses when the design's material does not resolve, which aborts the export before any
    // job is queued. The render physics follow the export's own engine, not the one the view
    // shows.
    let engine = request.params.engine;
    let mut base_scene =
        SceneSnapshot::capture_finished_for_engine(render_ctx, finished, engine)
            .map(|scene| apply_export_bounce_cap(scene, request.params.max_bounces))?;
    base_scene.engine = engine;
    base_scene.optical_diagnostics = request.diagnostics;
    Ok(base_scene)
}

/// Fans the lightings out over the captured scene and starts the queue.
fn export_pictures(
    ui: &MainWindow,
    deps: StartDeps,
    request: StillRequest,
    ready: ReadyStone,
    measures: &StoneMeasures,
) -> Result<(), String> {
    let StartDeps {
        render_ctx,
        mesh_bounding_radius,
        ..
    } = deps;
    let StillRequest {
        params,
        adaptive,
        path_cache,
        color_space,
        remote,
        presets,
        template,
        ..
    } = request;
    let ReadyStone {
        base_scene,
        names,
        export_dir,
        files,
    } = ready;
    let aspect = params.width.max(1) as f32 / params.height.max(1) as f32;
    let jobs = fan_out(
        &presets,
        &base_scene,
        &mesh_bounding_radius,
        aspect,
        &files,
        measures,
    );
    start_export_queue(
        ui,
        jobs,
        QueueRun {
            render_ctx,
            export_dir,
            names,
            template,
            params,
            adaptive,
            path_cache,
            color_space,
            remote,
        },
    )
}

/// What [`start_export_queue`] needs once the preset pictures are prepared.
struct QueueRun {
    render_ctx: Arc<Mutex<RenderContext>>,
    export_dir: PathBuf,
    names: DesignNames,
    template: String,
    params: ExportParams,
    adaptive: Option<AdaptiveSettings>,
    path_cache: Option<PathCacheSettings>,
    color_space: ColorSpace,
    remote: RemoteSelection,
}

/// The last step of Start Export: checks the pictures, holds the live viewport and runs the
/// queue.
fn start_export_queue(
    ui: &MainWindow,
    jobs: VecDeque<ExportJob>,
    run: QueueRun,
) -> Result<(), String> {
    let QueueRun {
        render_ctx,
        export_dir,
        names,
        template,
        params,
        adaptive,
        path_cache,
        color_space,
        remote,
    } = run;
    // Every picture of the queue is checked now: a preset of the fan-out can be ASET, and
    // the refusal must come before any render, not after the first one.
    let size = [params.width, params.height];
    if let Some(reason) = jobs
        .iter()
        .find_map(|job| crate::bridge::optical_overlay::export::still_refusal(&job.scene, size))
    {
        return Err(reason);
    }
    let total = jobs.len();

    // Pause live-viewport tracing for the whole queue. Remote-only traces nothing here (no
    // adapter, no local lane), so it leaves the viewport running. The queue owns the hold and
    // gives it back when it finishes.
    let hold = remote
        .compute_target
        .pauses_live_viewport()
        .then(|| LiveViewHold::acquire(&render_ctx));
    // Read now, so every job traces with the setting in force when the export started.
    let local_compute = RenderContext::lock(&render_ctx).local_compute_target;
    // The header indicator says so while the viewport is held still.
    ui.global::<ExportRunModel>()
        .set_live_view_paused(remote.compute_target.pauses_live_viewport());

    let queue = ExportQueue {
        jobs,
        total,
        current_index: 0,
        completed: Vec::new(),
        failures: Vec::new(),
        cancelled: false,
        current_handle: None,
        hold,
        export_dir,
        template,
        names,
        width: params.width,
        height: params.height,
        spp: params.samples_per_pixel,
        bounces: params.max_bounces,
        colorspace: color_space.label().to_string(),
        params,
        adaptive,
        path_cache,
        color_space,
        remote,
        local_compute,
        timeline: PictureTimeline::default(),
        residency: preset_maps::Residency::default(),
    };

    ui.global::<ExportModel>().set_is_exporting(true);
    ui.global::<ExportModel>().set_has_error(false);
    ui.global::<ExportModel>()
        .set_status_message(String::new().into());

    begin_queue(ui, &render_ctx, queue);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gui::{editor::Withheld, messages},
        gui::render::render_export::claim::cancel_preparing,
    };
    use pleochroma_cut_ui_units::on_ui_thread;

    fn deps(dir: &std::path::Path) -> StartDeps {
        let (store, _) =
            SettingsPersister::load(dir.join("settings.toml")).expect("the settings open");
        StartDeps {
            render_ctx: Arc::new(Mutex::new(RenderContext::default())),
            settings_store: Arc::new(store),
            mesh_bounding_radius: Arc::new(Mutex::new(1.5)),
        }
    }

    fn run(ui: &MainWindow, deps: &StartDeps) -> StartRun {
        let claim = DialogClaim::take(ui, Preparing::Start).expect("the dialog is free");
        let args = StillArgs {
            width: 64,
            height: 32,
            samples: 16,
            color_space_index: 0,
            compute_target_index: 0,
            max_bounces: 8,
        };
        StartRun {
            deps: deps.clone(),
            request: StillRequest::read(ui, &deps.settings_store, args)
                .expect("a valid request"),
            claim,
            files: MapFiles::default(),
        }
    }

    #[test]
    fn a_folder_answer_ends_or_goes_on_with_its_own_press() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            messages::install(&ui);
            let dir = tempfile::tempdir().expect("temp dir");
            let deps = deps(dir.path());
            let model = ui.global::<ExportModel>();

            folder_chosen(&ui, run(&ui, &deps), None);
            assert_eq!(model.get_status_message(), "Export cancelled.");
            assert!(!model.get_has_error());
            assert_eq!(model.get_preparing(), 0);

            let cancelled = run(&ui, &deps);
            assert!(cancel_preparing(&ui));
            model.set_status_message("newer".into());
            folder_chosen(&ui, cancelled, None);
            assert_eq!(model.get_status_message(), "newer");

            stone_ready(
                &ui,
                run(&ui, &deps),
                dir.path().to_path_buf(),
                Err(Withheld::Busy),
            );
            assert_eq!(
                model.get_status_message(),
                Withheld::Busy.message(crate::gui::editor::Refused::Export)
            );
            assert!(model.get_has_error());
            assert_eq!(model.get_preparing(), 0);
            assert!(!model.get_is_exporting());

            let cancelled = run(&ui, &deps);
            assert!(cancel_preparing(&ui));
            model.set_status_message("newer".into());
            stone_ready(
                &ui,
                cancelled,
                dir.path().to_path_buf(),
                Err(Withheld::Busy),
            );
            assert_eq!(model.get_status_message(), "newer");
        });
    }

    #[test]
    fn a_cancelled_press_ends_with_its_measurement() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            messages::install(&ui);
            let dir = tempfile::tempdir().expect("temp dir");
            let deps = deps(dir.path());
            let model = ui.global::<ExportModel>();
            let ready = || ReadyStone {
                base_scene: SceneSnapshot::capture(&deps.render_ctx).expect("Diamond resolves"),
                names: DesignNames::default(),
                export_dir: dir.path().to_path_buf(),
                files: MapFiles::default(),
            };

            let cancelled = run(&ui, &deps);
            assert!(cancel_preparing(&ui));
            model.set_status_message("newer".into());
            stone_measured(&ui, cancelled, ready(), Ok(StoneMeasures::default()));
            assert_eq!(model.get_status_message(), "newer");
            assert!(!model.get_is_exporting());

            let lost = "The stone could not be measured: x";
            stone_measured(&ui, run(&ui, &deps), ready(), Err(lost.to_owned()));
            assert_eq!(model.get_status_message(), lost);
            assert!(model.get_has_error());
            assert_eq!(model.get_preparing(), 0);
            assert!(!model.get_is_exporting());
        });
    }
}
