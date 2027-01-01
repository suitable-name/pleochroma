//! Tilt performance video export: the "Export tilt video" collapsible section of
//! `performance_graph_dialog.slint`. Renders one high-quality frame per swept angle
//! (posed exactly like the dialog's own curve/hover-preview, see
//! `tilt_hover_preview::camera_pose_for_axis_tilt`), optionally overlays the tilt
//! performance values (`overlay`), writes a numbered PNG sequence, then muxes an MP4
//! (ffmpeg) or GIF (fallback) -- see `encode`'s own module doc comment for the full
//! encoding chain.
//!
//! Split into: [`params`] (pure sweep/resolution math), [`metrics`] (reading the
//! dialog's already-computed curves at an arbitrary angle), [`overlay`] (layout
//! selection and the bundled bitmap font), [`template`] (the output folder-name
//! template), [`render`] (per-frame rendering, sharing the still-image export's own
//! local/remote core), [`encode`] (PNG -> MP4/GIF/README), and [`run`] (the background
//! thread tying all of those together) and [`settings`] (the section's values, read in one
//! place). This file keeps only the UI-thread wiring: validating those settings and handing
//! a fully-resolved request to `run::spawn`.
//!
//! # Same compute configuration as the still-image export
//!
//! Every frame renders through `bridge::export_thread::render_accumulation` -- the
//! SAME local CPU/GPU/hybrid + remote-worker render core the still-image export uses,
//! not a video-only tracer (see `render`'s own doc comment). [`build_request`] reads
//! the compute configuration from the SAME two sources the still-image export reads:
//! `RenderContext::local_compute_target` (the app's persisted CPU/CPU+GPU/GPU setting)
//! and `AppSettings::remote` (the one configured remote endpoint), plus the section's
//! own "Transfer" choice (full data or final picture only) and its own "Compute" pill,
//! the same three choices as the still-image export's
//! (`ComputeTarget::LocalOnly`/`RemoteOnly`/`Both`, see [`compute_target_of`]). The pill
//! is shown only with a remote configured and defaults to `Both`; without a remote the
//! video is `LocalOnly`. `RemoteOnly` is how a long video is sent away without taking
//! this computer's CPU and GPU: `frames::render_frames_tapped` then acquires no GPU backend,
//! and the render core runs no local lane, so this computer only receives, merges and
//! saves frames and encodes the video. A remote that is missing or drops fails the
//! frame (and so the video) with a message rather than falling back to local tracing.
//! Because a `LocalOnly` or `Both` sweep shares the GPU adapter and remote workers with
//! the rest of the app, it pauses the live viewport for its own duration exactly as a
//! still-image export does (a `LiveViewHold`, see the module doc of `run`)
//! -- never running two GPU programs at once. `RemoteOnly` does NOT pause it
//! (`ComputeTarget::pauses_live_viewport`): nothing local is traced, so the person keeps
//! working in the app while the remote renders.

// `pub`: the render job executor (`gui::render_jobs`) drives the same frame loop,
// encoder and sweep maths. `overlay` and `render` stay private to this group.
mod advanced_in_use;
mod direct;
pub mod encode;
pub(in crate::gui) mod finish;
pub mod frames;
pub mod metrics;
mod overlay;
pub(in crate::gui) mod ownership;
pub mod params;
mod pose_preview;
mod render;
pub mod run;
mod settings;
pub mod template;

use advanced_in_use::HiddenTiltVideoSettings;
use crate::{
    ActivityModel, ExportModel, HiddenTiltVideoValues, MainWindow, TiltModel, TiltVideoExportModel,
    bridge::{
        export_thread::{
            ComputeTarget, RemoteSelection, SceneSnapshot, filename_template::TemplateContext,
        },
        render_thread::RenderContext,
    },
    gui::{
        background::{Lost, run_in_background},
        model_sync::tracked_rows,
        render::output_defaults::tilt_run_key,
    },
    settings::{ExportTransfer, SettingsPersister, TiltVideoCompute},
};
use pleochroma::{
    cast::f64_to_f32,
    color::metrics::PROFILE_AZIMUTHS_DEG,
};
use pleochroma_solid::preview::StoneGeometryBuf;
use settings::{VideoSettings, axis_order, model_sweep, selected_axes};
use slint::{ComponentHandle, Model};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

/// Whichever video-export run is currently in flight, if any: the
/// `crate::ActivityModel` id `handle_start_video_export` registered for it
/// paired with its own cancel flag -- see [`setup_video_export_callback`]'s own
/// doc comment on `current_run` for why both travel together.
type CurrentExportRun = Arc<Mutex<Option<(i32, Arc<AtomicBool>)>>>;

/// Wires `TiltVideoExportModel`'s callbacks. Called from
/// `tilt_profile::setup_tilt_profile_callback`, which the main-window callback setup calls.
pub(in crate::gui) fn setup_video_export_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    // `Some((activity_id, cancel))` for whichever run is currently in flight --
    // `on_cancel_video_export` signals THIS one; a fresh `on_start_video_export`
    // replaces it with a new pair once the previous run has finished (guarded by
    // `TiltVideoExportModel.is_exporting`, so two runs are never in flight at once).
    // `activity_id` is the `crate::ActivityModel` id `handle_start_video_export`
    // registered via `invoke_start_external` -- `on_external_cancel` below
    // reaches back through this SAME `Arc<AtomicBool>` when a cancel click lands
    // on the status strip's own activity chip instead of this dialog's own
    // Cancel button.
    let current_run: CurrentExportRun = Arc::new(Mutex::new(None));

    // The section's Start and End pictures (`pose_preview`).
    pose_preview::setup(ui, render_ctx);

    // The axis chips' order (`toggle_video_axis`): the order they are clicked in.
    setup_axis_order(ui);

    // What the section says about ffmpeg, before anything is rendered.
    setup_encoder_check(ui);

    ui.global::<TiltVideoExportModel>()
        .on_frame_count(|start, end, step, chosen| {
            params::frame_count(start, end, &step, &tracked_rows(&chosen))
        });
    ui.global::<TiltVideoExportModel>()
        .on_rendered_frame_count(|start, end, step, chosen| {
            params::rendered_frame_count(start, end, &step, &tracked_rows(&chosen))
        });

    ui.global::<TiltVideoExportModel>()
        .on_asks_first(params::asks_first);
    ui.global::<TiltVideoExportModel>()
        .on_advanced_in_use(|held: HiddenTiltVideoValues| {
            HiddenTiltVideoSettings {
                color_space_index: held.color_space_index,
                bounce_index: held.bounce_index,
                transfer_index: held.transfer_index,
                uses_coordinator: held.uses_coordinator,
                filename_template: held.filename_template.as_str(),
            }
            .in_use()
        });
    let ui_weak_key = ui.as_weak();
    ui.global::<TiltVideoExportModel>().on_run_key(move |axis| {
        ui_weak_key
            .upgrade()
            .map_or_default(|ui| tilt_run_key(&ui, axis).into())
    });

    ui.global::<TiltVideoExportModel>()
        .on_step_problem(|text| {
            params::step_of_text(&text)
                .err()
                .unwrap_or_default()
                .into()
        });
    ui.global::<TiltVideoExportModel>().on_step_value(|text| {
        params::step_of_text(&text).map_or(0.0, |step| f64_to_f32(step.degrees()))
    });

    setup_remember_on_close(ui, settings_store);

    setup_resolution_callbacks(ui);

    setup_name_preview(ui, render_ctx);

    let ui_weak_start = ui.as_weak();
    let render_ctx_start = render_ctx.clone();
    let settings_store_start = settings_store.clone();
    let current_run_start = current_run.clone();
    ui.global::<TiltVideoExportModel>()
        .on_start_video_export(move |axis_index: i32| {
            let Some(ui) = ui_weak_start.upgrade() else {
                return;
            };
            direct::handle_start_video_export(
                &ui,
                &render_ctx_start,
                &settings_store_start,
                &current_run_start,
                axis_index,
            );
        });

    // The "Compute" pill's choice is remembered across restarts (seeded at startup by
    // `gui::startup_settings`); the debounced writer coalesces rapid clicks.
    let settings_store_compute = Arc::clone(settings_store);
    ui.global::<TiltVideoExportModel>()
        .on_compute_target_picked(move |index| {
            let choice = TiltVideoCompute::from_index(index);
            settings_store_compute.update(|s| s.settings.tilt_video_compute_target = choice);
        });

    let current_run_cancel = current_run.clone();
    ui.global::<TiltVideoExportModel>()
        .on_cancel_video_export(move || {
            if let Some((_, cancel)) = current_run
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
            {
                cancel.store(true, Ordering::Relaxed);
            }
        });

    // The reverse half of `ui/models/activity.slint`'s own bridge doc comment --
    // a Cancel click on the status strip's `ActivityChip` (as opposed to this
    // dialog's own Cancel button, which calls `cancel_video_export` above
    // directly) reaches `ActivityRegistry`'s central `on_cancel` handler first,
    // which finds no local Rust closure for an id started via
    // `invoke_start_external` and instead invokes THIS callback. Only this
    // module registers it (see that same doc comment on why a second
    // externally-cancellable activity kind would need to filter by id/kind
    // itself).
    ui.global::<ActivityModel>().on_external_cancel(move |id| {
        let run = current_run_cancel
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((running_id, cancel)) = run.as_ref()
            && *running_id == id
        {
            cancel.store(true, Ordering::Relaxed);
        }
    });
}

/// Wires the "Resolves to" preview of the folder name.
///
/// It builds the `TemplateContext`/`VideoTemplateExtras` pair as `build_request` does for the
/// real export ([`build_video_template_context`]), from the open design, material and settings
/// and the axis the dialog passes in. `selected_axis_index` is Slint-local state of the dialog
/// that no model tracks, so it travels as the callback's second argument.
fn setup_name_preview(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let ui_weak = ui.as_weak();
    let render_ctx = Arc::clone(render_ctx);
    // A template with `{distance}` measures the stone once, not once for each typed key.
    let kept_radius = KeptRadius::default();
    // The name follows every setting by itself: Rust reads the properties while the text is
    // computed, and Slint notes each of them. `video_axes` is passed because a list that
    // changes in place is seen only through `tracked_rows`. The request key is not read.
    ui.global::<TiltVideoExportModel>()
        .on_preview_video_folder_name(move |raw_template, axis_index, chosen, _request_key| {
            // Registers the chips: the name is read off the model, but the preview must follow
            // a chip changed in place.
            let _ = tracked_rows(&chosen);
            let Some(ui) = ui_weak.upgrade() else {
                // No live window to read settings from (e.g. mid-teardown) -- falls
                // back to the fixed sample rather than panicking.
                return template::resolve_folder_name(
                    &raw_template,
                    &sample_template_context(),
                    &sample_template_extras(),
                )
                .into();
            };
            let Some((ctx, extras)) =
                live_template_context(&ui, &render_ctx, axis_index, &raw_template, &kept_radius)
            else {
                return slint::SharedString::default();
            };
            template::resolve_folder_name(&raw_template, &ctx, &extras).into()
        });
}

/// Wires the question whether an MP4 can be made. It runs a program, so it never runs here.
fn setup_encoder_check(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    ui.global::<TiltVideoExportModel>().on_check_encoder(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        run_in_background(
            "video-encoder-check",
            &ui,
            encode::mp4_support,
            show_encoder,
        );
    });
}

/// Shows what ffmpeg can make of the video. A question that got no answer shows nothing; it
/// never blocks a start.
fn show_encoder(ui: &MainWindow, answer: Result<encode::Mp4Support, Lost>) {
    let note = match answer {
        Ok(support) => support.note(),
        Err(lost) => {
            tracing::warn!("{}", lost.sentence("ffmpeg could not be looked for"));
            ""
        }
    };
    ui.global::<TiltVideoExportModel>()
        .set_encoder_note(note.into());
}

/// Wires what the section asks about its resolution.
fn setup_resolution_callbacks(ui: &MainWindow) {
    let model = ui.global::<TiltVideoExportModel>();
    // The single source of truth for "which `resolution_preset` index means Custom" --
    // the custom-size fields of `performance_graph/tilt_video_export_section.slint` read this
    // instead of hard-coding the preset table's length a second time.
    model.on_custom_resolution_index(|| params::CUSTOM_RESOLUTION_INDEX);
    model.on_video_size_note(|preset, width, height| {
        let (width, height) = params::resolve_resolution(preset, width, height);
        params::size_note(width, height).into()
    });
}

/// The queue's "Add to Queue" entry for a tilt video: resolves the export folder and the
/// finished stone like [`direct::handle_start_video_export`], then builds the request with
/// [`build_request`] and hands it to `on_ready` without starting or creating anything.
///
/// `on_ready` gets `Ok(Some(request))` (its `out_dir` is only the candidate folder),
/// `Ok(None)` when the person closed the folder picker, or `Err` with the reason no request
/// could be built. It runs on the UI thread, possibly after a picker or a solve, so it holds
/// no borrow of anything.
pub(in crate::gui) fn prepare_queued_video(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    axis_index: i32,
    on_ready: impl FnOnce(&MainWindow, Result<Option<run::VideoExportRequest>, String>) + 'static,
) {
    // Before the folder is asked: a text that is no step makes no video.
    if let Some(reason) = step_refusal(ui) {
        on_ready(ui, Err(reason));
        return;
    }
    let render_ctx = Arc::clone(render_ctx);
    let settings_store = Arc::clone(settings_store);
    let settings_store_dir = Arc::clone(&settings_store);
    resolve_export_directory_then(ui, &settings_store_dir, move |ui, export_dir| {
        let Some(export_dir) = export_dir else {
            on_ready(ui, Ok(None));
            return;
        };
        if !crate::gui::editor::drain_pending_edits(ui) {
            return;
        }
        let render_ctx_later = Arc::clone(&render_ctx);
        crate::gui::editor::finished_stone_then(
            ui,
            &render_ctx,
            |ui| {
                let model = ui.global::<TiltVideoExportModel>();
                model.set_has_error(false);
                model.set_status_message("Preparing the finished stone...".into());
            },
            move |ui, finished| match finished {
                Ok(finished) => {
                    let request = build_request(
                        ui,
                        &render_ctx_later,
                        &settings_store,
                        axis_index,
                        &export_dir,
                        finished.as_ref(),
                    );
                    // A queued video remembers its values like a started one.
                    if let Ok(request) = &request {
                        crate::gui::render::output_defaults::remember_tilt(
                            ui,
                            &settings_store,
                            sends_to_remote(request),
                        );
                    }
                    on_ready(ui, request.map(Some));
                }
                Err(withheld) => on_ready(
                    ui,
                    Err(withheld.message(crate::gui::editor::Refused::AddToQueue)),
                ),
            },
        );
    });
}

/// Closing the Tilt Performance dialog keeps the section's values, even without a video. A
/// closing dialog sends nothing to the remote, so the transfer choice stays as it was.
fn setup_remember_on_close(ui: &MainWindow, settings_store: &Arc<SettingsPersister>) {
    let ui_weak = ui.as_weak();
    let settings_store = Arc::clone(settings_store);
    ui.global::<TiltModel>().on_dialog_closed(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        crate::gui::render::output_defaults::remember_tilt(&ui, &settings_store, false);
    });
}

/// Whether `request` sends work to the remote: only then does its transfer choice count as the
/// one to remember.
const fn sends_to_remote(request: &run::VideoExportRequest) -> bool {
    request.remote.worker.is_some()
        && !matches!(request.remote.compute_target, ComputeTarget::LocalOnly)
}

/// The metric readings the dialog asks to print on the frames; none when "Show Values" is off.
fn metric_selection(ui: &MainWindow) -> metrics::MetricSelection {
    let model = ui.global::<TiltVideoExportModel>();
    let show = model.get_show_values();
    let chosen = [
        model.get_metric_brilliance(),
        model.get_metric_windowing(),
        model.get_metric_extinction(),
        model.get_metric_tilt_brilliance(),
        model.get_metric_angle(),
    ];
    metrics::MetricSelection::of(
        metrics::Metric::ALL
            .into_iter()
            .zip(chosen)
            .filter(|&(_, checked)| show && checked)
            .map(|(metric, _)| metric),
    )
}

/// Gathers and validates every `TiltVideoExportModel` setting into a fully-resolved
/// [`run::VideoExportRequest`], or an `Err` message for whichever setting made the request
/// unrunnable (an empty sweep or a not-yet-computed curve). The caller resolves `export_dir`
/// (see [`resolve_export_directory_then`]), because the folder picker runs off the UI thread.
fn build_request(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    axis_index: i32,
    export_dir: &std::path::Path,
    finished: Option<&StoneGeometryBuf>,
) -> Result<run::VideoExportRequest, String> {
    let video = VideoSettings::from_model(ui, axis_index)?;
    let model = ui.global::<TiltVideoExportModel>();
    let total_frames = video.total_frames;
    if total_frames == 0 {
        return Err("The angle range/step must produce at least one frame.".to_string());
    }
    if total_frames > params::CONFIRM_FRAME_THRESHOLD {
        // The dialog itself already made the user confirm a run this large
        // (`confirmed_request`/`needs_start_confirmation` in `tilt_video_export_section.slint`)
        // -- this is just an observability breadcrumb for whoever reads the log of a
        // multi-hour run, not a second gate.
        tracing::info!("Starting a large tilt video export: {total_frames} frames");
    }

    // The rows on screen are the video's curves only when the sweep that produced them was
    // measured for exactly the scene being exported; rows left from another design (an
    // unmeasurable input, a sweep still running) never reach the frames.
    if super::tilt_profile::current_measurements(ui, render_ctx, finished).is_none() {
        return Err(
            "The tilt curves on screen are not measured for this design yet; wait for the sweep to finish."
                .to_string(),
        );
    }
    let curves = video
        .axes
        .iter()
        .map(|&axis| read_axis_curves(ui, axis))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| "The tilt sweep hasn't finished computing yet.".to_string())?;

    let engine = video.engine;
    let scene = video_scene(ui, render_ctx, finished, engine, video.max_bounces)?;
    // The scene capture has already released its lock, so the lock here is short.
    let local_compute = RenderContext::lock(render_ctx).local_compute_target;
    let remote = video_remote(ui, settings_store, engine);

    let selection = metric_selection(ui);

    let raw_template = model.get_filename_template();
    let raw_template = if raw_template.is_empty() {
        template::DEFAULT_VIDEO_TEMPLATE
    } else {
        raw_template.as_str()
    };
    let named = NamedScene::of_snapshot(&scene);
    let distance = named_distance(raw_template, (video.width, video.height), || {
        frames::stone_radius(&named.planes)
    });
    let (template_ctx, extras) = build_video_template_context(
        &crate::gui::render::render_export::wiring::design_naming(ui, render_ctx),
        &named,
        &video,
        distance,
    );
    let folder_name = template::resolve_folder_name(raw_template, &template_ctx, &extras);
    // The candidate folder only: the direct export makes it unique and creates it on its own
    // thread (`run::spawn`), the queue reserves it against its other jobs (`render_jobs`).
    let out_dir = export_dir.join(&folder_name);

    Ok(run::VideoExportRequest {
        scene,
        axes: video.axes,
        start_deg: video.sweep.start_deg,
        end_deg: video.sweep.end_deg,
        step_deg: video.sweep.step.degrees(),
        total_frames,
        fps: video.fps,
        width: video.width,
        height: video.height,
        samples_per_pixel: video.samples_per_pixel,
        color_space: video.color_space,
        out_dir,
        out_name: folder_name,
        selection,
        curves,
        keep_frames: model.get_keep_frames(),
        remote,
        local_compute,
        // "Adaptive Sampling" for every frame: the samples above are its cap.
        adaptive: crate::gui::render::output_defaults::tilt_adaptive(
            ui,
            engine,
            video.samples_per_pixel,
        ),
        // "Path Cache" for every frame; "Keep Path Cache for This Video" persists them.
        path_cache: crate::gui::render::output_defaults::tilt_path_cache(ui, engine),
    })
}

/// The scene every frame of the video starts from, captured for the video's own `engine` (so
/// the render physics follow it and not the engine the view shows) with the section's choices
/// applied.
///
/// The export's own bounce cap, `max_bounces`, not the live viewport's: the same rule as the
/// still export's `apply_export_bounce_cap` (`gui::render::render_export::queue`). The video
/// shows the FINISHED gem whatever the Cut slider says (the tilt curves were swept for it too):
/// `finished` is that stone, resolved by the caller (see `gui::editor::finished_stone`).
///
/// # Errors
///
/// The capture's reason, or the optical diagnostics' refusal, said before the first frame
/// renders and not after it.
fn video_scene(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    finished: Option<&StoneGeometryBuf>,
    engine: pleochroma::renderer::engine::EngineSpec,
    max_bounces: u32,
) -> Result<SceneSnapshot, String> {
    let model = ui.global::<TiltVideoExportModel>();
    let mut scene = SceneSnapshot::capture_finished_for_engine(render_ctx, finished, engine)?;
    // A tilt video shows the stone as designed, whatever the Stone Pose.
    scene.clear_stone_pose();
    // The stone shadow and the tray reflection of the live picture, only when the section's
    // switches ask for them. The one rule for a direct video and a queued job alike: the job
    // freezes this scene.
    frames::apply_tray_effects(
        &mut scene,
        frames::TiltTrayEffects {
            stone_shadow: model.get_stone_shadow(),
            tray_reflection: model.get_tray_reflection(),
        },
    );
    scene.max_bounces = max_bounces;
    scene.engine = engine;
    // "Turn Stone 90°": a quarter turn of the picture on top of the live view's own roll, for
    // every frame (`frames` adds each axis's roll to it; the Start and End pictures match).
    // The framing is the video's own (centred, fitted distance; `frames::video_distance`),
    // never the live view's zoom or pan, so the quarter turn only rolls the picture.
    if model.get_quarter_turn() {
        scene.camera_roll += std::f32::consts::FRAC_PI_2;
    }
    if !scene.engine.is_ray() && ui.global::<crate::OpticalModel>().get_include_video() {
        scene.optical_diagnostics = Some(crate::bridge::optical_overlay::presentation(ui));
    }
    if let Some(reason) = crate::bridge::optical_overlay::export::refusal(&scene) {
        return Err(reason.to_string());
    }
    Ok(scene)
}

/// The same compute configuration the still-image export reads (see this module's doc): the one
/// configured remote endpoint, the section's own "Transfer" choice and its "Compute" pill.
fn video_remote(
    ui: &MainWindow,
    settings_store: &Arc<SettingsPersister>,
    engine: pleochroma::renderer::engine::EngineSpec,
) -> RemoteSelection {
    let model = ui.global::<TiltVideoExportModel>();
    let worker = settings_store.snapshot().settings.remote_worker();
    RemoteSelection {
        compute_target: compute_target_of(
            model.get_compute_target_index(),
            crate::bridge::render_thread::remote_allowed(engine)
                && crate::gui::remote::current_availability(ui).configured
                && worker.is_some(),
        ),
        worker,
        transfer: ExportTransfer::from_index(model.get_transfer_index()),
        contribute_local: settings_store
            .snapshot()
            .settings
            .remote_flags
            .contribute_to_final_picture,
    }
}

/// The engines a video uses for the section's "Compute" pill index (0 = Local only,
/// 1 = Remote only, 2 = Local + Remote, the still-image export's own order). Without a
/// configured remote the pill is hidden and the video renders locally whatever the index
/// holds (a stale "Remote only" must not fail a video that has no remote to fail on).
const fn compute_target_of(index: i32, remote_configured: bool) -> ComputeTarget {
    if !remote_configured {
        return ComputeTarget::LocalOnly;
    }
    match index {
        0 => ComputeTarget::LocalOnly,
        1 => ComputeTarget::RemoteOnly,
        _ => ComputeTarget::Both,
    }
}

/// Reads `axis_index`'s already-computed 181-point curves out of `TiltModel` (populated
/// by `gui::tilt::tilt_profile`'s background sweep, which the dialog always launches
/// before the video export section can be interacted with). `None` if the axis is out
/// of range or the sweep for it hasn't landed yet (fewer than 181 points).
fn read_axis_curves(ui: &MainWindow, idx: usize) -> Option<metrics::MetricCurves> {
    let tilt = ui.global::<TiltModel>();
    let to_vec = |row: slint::ModelRc<f32>| row.iter().collect::<Vec<f32>>();

    let brilliance = to_vec(tilt.get_graph_brilliance_extra_axes().row_data(idx)?);
    let windowing = to_vec(tilt.get_graph_windowing_extra_axes().row_data(idx)?);
    let extinction = to_vec(tilt.get_graph_extinction_extra_axes().row_data(idx)?);
    if brilliance.len() < 181 || windowing.len() < 181 || extinction.len() < 181 {
        return None;
    }
    Some(metrics::MetricCurves {
        brilliance,
        windowing,
        extinction,
    })
}

/// The output directory: `ExportModel.directory` (the still export's remembered folder) when one
/// is set, otherwise a native folder picker whose choice is stored as the export folder, as in the
/// still export dialog (`AppSettings::export_directory`). The picker runs off the UI thread via
/// `gui::pickers::pick`. `on_done` gets `None` for a cancelled picker, and the callers then start
/// no export.
fn resolve_export_directory_then(
    ui: &MainWindow,
    settings_store: &Arc<SettingsPersister>,
    on_done: impl FnOnce(&MainWindow, Option<PathBuf>) + 'static,
) {
    if let Some(dir) = crate::gui::render::render_export::chosen_export_dir(
        ui.global::<ExportModel>().get_directory().as_str(),
    ) {
        on_done(ui, Some(dir));
        return;
    }
    // Stored as the export folder, like a folder chosen in the still export dialog.
    let settings_store = Arc::clone(settings_store);
    crate::gui::pickers::pick(
        ui,
        crate::gui::pickers::PickerRequest {
            kind: crate::gui::pickers::PickerKind::PickFolder,
            title: Some("Choose an Export Folder".to_string()),
            filters: Vec::new(),
            default_file_name: None,
            start_at: None,
        },
        move |ui, dir| {
            if let Some(dir) = &dir {
                let dir_string = dir.to_string_lossy().into_owned();
                settings_store.update(|s| s.settings.export_directory.clone_from(&dir_string));
                ui.global::<ExportModel>().set_directory(dir_string.into());
            }
            on_done(ui, dir);
        },
    );
}

/// Why the step field stops a video, `None` when it holds a step.
fn step_refusal(ui: &MainWindow) -> Option<String> {
    model_sweep(&ui.global::<TiltVideoExportModel>()).err()
}

/// The play order after a click on `axis`'s chip, the order the chips were clicked in: an axis
/// not chosen yet plays last; a chosen one leaves and the ones after it move up. Leaving the
/// last one empties the list, which is the chart's axis alone again ([`selected_axes`]).
fn toggled_axes(order: &[usize], axis: usize) -> Vec<usize> {
    let mut next = order.to_vec();
    match next.iter().position(|&chosen| chosen == axis) {
        Some(at) => {
            next.remove(at);
        }
        None => next.push(axis),
    }
    next
}

/// Writes a play order back to the section's `video_axes`.
fn set_video_axes(model: &TiltVideoExportModel<'_>, order: &[usize]) {
    let list: Vec<i32> = order
        .iter()
        .filter_map(|&axis| i32::try_from(axis).ok())
        .collect();
    model.set_video_axes(slint::ModelRc::new(slint::VecModel::from(list)));
}

/// The chips' clicks: [`toggled_axes`] on `video_axes`.
fn setup_axis_order(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    ui.global::<TiltVideoExportModel>()
        .on_toggle_video_axis(move |axis| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Ok(axis) = usize::try_from(axis) else {
                return;
            };
            if axis >= PROFILE_AZIMUTHS_DEG.len() {
                return;
            }
            let model = ui.global::<TiltVideoExportModel>();
            let order = axis_order(model.get_video_axes().iter());
            set_video_axes(&model, &toggled_axes(&order, axis));
        });
}

/// The azimuth of one chart axis in whole degrees, `"0"` for an index off the chart.
fn axis_degrees(index: usize) -> String {
    PROFILE_AZIMUTHS_DEG
        .get(index)
        .map_or_else(|| "0".to_string(), |deg| format!("{deg:.0}"))
}

/// The axes' azimuth labels for `{axis}` in the folder-name template: `"45"` for one
/// axis, `"0+90"` for several.
fn axes_label(axes: &[usize]) -> String {
    let labels: Vec<String> = axes.iter().map(|&index| axis_degrees(index)).collect();
    if labels.is_empty() {
        "0".to_string()
    } else {
        labels.join("+")
    }
}

mod naming;
use naming::{
    KeptRadius, NamedScene, build_video_template_context, live_template_context, named_distance,
    sample_template_context, sample_template_extras,
};

#[cfg(test)]
mod tests;
