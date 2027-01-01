//! Slint callback wiring for the export dialog: kicking off/cancelling a fan-out
//! export ([`setup_render_export_callbacks`]), and the dialog's smaller supporting
//! callbacks (remote-availability probe, preset-fanout list, output-location fields,
//! per-preset checkbox toggle).

mod naming;
mod preview;
mod start;

pub(in crate::gui) use naming::design_naming;

use super::{
    claim,
    map_files::MapFiles,
    preset_maps,
    queue::{ExportJob, cancel_running},
    request::StillArgs,
    stone_measures::StoneMeasures,
};
use crate::{
    ExportModel, LightingPresetItem, MainWindow,
    bridge::export_thread::{self, SceneSnapshot},
    gui::{
        remote::publish_availability,
        render::output_defaults,
        thread_start::{refusal_sentence, start_thread},
    },
    settings::{
        LightingPreset as SavedLightingPreset, SettingsPersister, model::RemoteAvailability,
    },
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

/// Wires the export dialog's callbacks. Start Export itself is in [`start`].
pub(in crate::gui) fn setup_render_export_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<crate::bridge::render_thread::RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    mesh_bounding_radius: &Arc<Mutex<f64>>,
) {
    setup_check_remote_availability_callback(ui, settings_store);
    setup_populate_export_fanout_presets_callback(ui, settings_store);
    setup_dialog_closed_callback(ui, settings_store);
    setup_toggle_export_preset_selected_callback(ui);
    setup_export_output_location_callbacks(ui, render_ctx, settings_store);
    super::advanced::setup_advanced_in_use_callback(ui);

    let deps = start::StartDeps {
        render_ctx: render_ctx.clone(),
        settings_store: settings_store.clone(),
        mesh_bounding_radius: mesh_bounding_radius.clone(),
    };
    let ui_weak_start = ui.as_weak();
    ui.global::<ExportModel>().on_start_export(
        move |width: i32,
              height: i32,
              samples: i32,
              color_space_index: i32,
              compute_target_index: i32,
              max_bounces: i32| {
            let Some(ui) = ui_weak_start.upgrade() else {
                return;
            };
            let args = StillArgs {
                width,
                height,
                samples,
                color_space_index,
                compute_target_index,
                max_bounces,
            };
            start::start(&ui, &deps, args);
        },
    );

    let ui_weak_cancel = ui.as_weak();
    ui.global::<ExportModel>().on_cancel_export(move || {
        // What is still being prepared is cancelled first; only a started queue is left then.
        if let Some(ui) = ui_weak_cancel.upgrade()
            && claim::cancel_preparing(&ui)
        {
            return;
        }
        cancel_running();
    });
}

/// The export folder: the configured one, or a native FOLDER picker (not Save-As, the
/// filename template owns the name) when none is set. A picked folder is persisted at once,
/// so no later export in this session or the next prompts again.
///
/// `on_done` gets `Some(folder)`, or `None` after the person closed the picker; the caller says
/// what that means.
/// The picker runs off the UI thread via `gui::pickers::pick`, so `on_done` may run later.
pub(in crate::gui) fn resolve_export_dir_then(
    ui: &MainWindow,
    settings_store: &Arc<SettingsPersister>,
    on_done: impl FnOnce(&MainWindow, Option<PathBuf>) + 'static,
) {
    if let Some(dir) =
        super::chosen_export_dir(&settings_store.snapshot().settings.export_directory)
    {
        on_done(ui, Some(dir));
        return;
    }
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
            let Some(dir) = dir else {
                on_done(ui, None);
                return;
            };
            let dir_string = dir.to_string_lossy().into_owned();
            settings_store.update(|s| s.settings.export_directory.clone_from(&dir_string));
            // The dialog's Output Location field reads this, so it shows the folder just used
            // instead of the "Chosen on first export" placeholder.
            ui.global::<ExportModel>().set_directory(dir_string.into());
            on_done(ui, Some(dir));
        },
    );
}

/// The export queue's jobs: the base scene first, then one per lighting of `presets`. `aspect`
/// is the picture's width over its height, which a product-shot lighting frames the stone for.
///
/// The lightings were chosen at the click. No HDR map is decoded here: a picture keeps the map
/// it needs as a reference ([`ExportJob::pending_map`]) and is prepared right before it renders
/// ([`preset_maps::next_step`]). A lighting whose map file `files` calls no map becomes a
/// refused job ([`ExportJob::refusal`]) at once.
pub(in crate::gui) fn fan_out(
    presets: &[SavedLightingPreset],
    base_scene: &SceneSnapshot,
    mesh_bounding_radius: &Mutex<f64>,
    aspect: f32,
    files: &MapFiles,
    measures: &StoneMeasures,
) -> VecDeque<ExportJob> {
    let radius = *mesh_bounding_radius
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    preset_maps::fan_out_jobs(base_scene, presets, radius, aspect, files, measures)
}

/// Wires `check_remote_availability`, which the export dialog fires each time it opens
/// (`ExportModel`'s `changed is_open`), to a background probe of the first configured
/// worker. The result sets the dialog's remote availability and unavailable reason, so the
/// Compute pill greys out Remote and Local+Remote with a reason. The probe blocks, so it runs on
/// its own thread and the result returns through `upgrade_in_event_loop`, as in
/// `gui::remote::worker_callbacks`.
fn setup_check_remote_availability_callback(
    ui: &MainWindow,
    settings_store: &Arc<SettingsPersister>,
) {
    let settings_store = settings_store.clone();
    let ui_weak = ui.as_weak();
    let requests = Arc::new(AtomicU64::new(0));
    ui.global::<ExportModel>()
        .on_check_remote_availability(move || {
            let (revision, endpoint) = settings_store.remote_snapshot();
            let worker = endpoint.map(|endpoint| endpoint.connection);
            let configured = worker.is_some();
            let request = requests.fetch_add(1, Ordering::Relaxed) + 1;
            let requests = Arc::clone(&requests);
            let settings_store = Arc::clone(&settings_store);
            let ui_weak_result = ui_weak.clone();
            let ui_refused = ui_weak.clone();
            let started = start_thread("export-remote-probe", move || {
                let result = export_thread::probe_remote(worker.as_ref())
                    .map(|_capability| ())
                    .map_err(|reason| reason.message());
                let _ = ui_weak_result.upgrade_in_event_loop(move |ui| {
                    let active = (
                        settings_store.remote_revision(),
                        requests.load(Ordering::Relaxed),
                    );
                    let Some(shown) =
                        probe_outcome((revision, request), active, configured, result)
                    else {
                        return;
                    };
                    publish_availability(&ui, shown.availability);
                    ui.global::<ExportModel>()
                        .set_remote_unavailable_reason(shown.reason.into());
                });
            });
            if let Err(error) = started
                && let Some(ui) = ui_refused.upgrade()
            {
                // Remote stays unchosen with the reason; opening the dialog again retries.
                let what = "The remote could not be checked";
                publish_availability(
                    &ui,
                    RemoteAvailability {
                        configured,
                        reachable_render_capable: false,
                    },
                );
                ui.global::<ExportModel>()
                    .set_remote_unavailable_reason(refusal_sentence(what, &error).into());
            }
        });
}

/// What a finished probe shows in the export dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProbeShown {
    availability: RemoteAvailability,
    reason: String,
}

/// The availability and reason a probe publishes, or `None` when a newer probe or a settings
/// change has made its stamp (`probe`, against the `active` one) outdated.
fn probe_outcome(
    probe: (u64, u64),
    active: (u64, u64),
    configured: bool,
    result: Result<(), String>,
) -> Option<ProbeShown> {
    if probe != active {
        return None;
    }
    Some(match result {
        Ok(()) => ProbeShown {
            availability: RemoteAvailability {
                configured,
                reachable_render_capable: configured,
            },
            reason: String::new(),
        },
        Err(reason) => ProbeShown {
            availability: RemoteAvailability {
                configured,
                reachable_render_capable: false,
            },
            reason,
        },
    })
}

/// Rebuilds the export dialog's preset fan-out list (`ExportModel.fanout_presets`) from the
/// presets that are currently `export_usable`, each unchecked. It runs on every dialog open, so
/// a preset marked since the last open is picked up and an earlier check does not carry over.
fn setup_populate_export_fanout_presets_callback(
    ui: &MainWindow,
    settings_store: &Arc<SettingsPersister>,
) {
    let settings_store = settings_store.clone();
    let ui_weak = ui.as_weak();
    ui.global::<ExportModel>()
        .on_populate_fanout_presets(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let snapshot = settings_store.snapshot();
            let items: Vec<LightingPresetItem> = snapshot
                .presets
                .into_iter()
                .filter(|p| p.flags.export_usable)
                .map(|p| LightingPresetItem {
                    id: p.key().into(),
                    name: p.name.into(),
                    built_in: p.flags.built_in,
                    export_usable: true,
                    has_env_map: p.env_map_path.is_some(),
                    selected: false,
                })
                .collect();
            ui.global::<ExportModel>()
                .set_fanout_presets(ModelRc::new(VecModel::from(items)));
            ui.global::<ExportModel>().set_fanout_selected_count(0);
            // The output location is refreshed on every open, so an edit made elsewhere in the
            // settings is shown.
            ui.global::<ExportModel>()
                .set_directory(snapshot.settings.export_directory.clone().into());
            ui.global::<ExportModel>()
                .set_filename_template(snapshot.settings.export_filename_template.clone().into());
            // Size, samples, color space, compute and bounces start from the last run's values.
            // Transfer starts from the remote endpoint's default until a run chose one. See
            // `gui::render::output_defaults`.
            output_defaults::seed_still_dialog(&ui, &snapshot.settings);
        });
}

/// Drops the result the dialog showed. While an export runs or is prepared the status line is
/// still in use and stays.
fn drop_seen_result(ui: &MainWindow) {
    let model = ui.global::<ExportModel>();
    if !model.get_settings_locked() {
        model.set_has_error(false);
        model.set_status_message("".into());
    }
}

/// Closing the dialog keeps its values for the next time it opens, even without an export, and
/// drops the result it showed. A closing dialog sends nothing to the remote, so the transfer
/// choice stays as it was.
fn setup_dialog_closed_callback(ui: &MainWindow, settings_store: &Arc<SettingsPersister>) {
    let ui_weak = ui.as_weak();
    let settings_store = Arc::clone(settings_store);
    ui.global::<ExportModel>().on_dialog_closed(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        output_defaults::remember_still(&ui, &settings_store, false);
        drop_seen_result(&ui);
    });
}

/// Wires the "Change..." export-directory button and the filename-template text
/// field's live-edit persistence -- see `export_dialog.slint`'s "Output Location"
/// section for both controls.
fn setup_export_output_location_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<crate::bridge::render_thread::RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let settings_store_dir = settings_store.clone();
    let ui_weak_dir = ui.as_weak();
    ui.global::<ExportModel>().on_change_directory(move || {
        let Some(ui) = ui_weak_dir.upgrade() else {
            return;
        };
        let current = settings_store_dir.snapshot().settings.export_directory;
        let settings_store_dir = settings_store_dir.clone();
        // The picker runs off the UI thread via `gui::pickers::pick`. Cancelling
        // leaves the previously configured directory untouched -- same "declining
        // changes nothing" convention this dialog's other pickers follow.
        crate::gui::pickers::pick(
            &ui,
            crate::gui::pickers::PickerRequest {
                kind: crate::gui::pickers::PickerKind::PickFolder,
                title: Some("Choose an Export Folder".to_string()),
                filters: Vec::new(),
                default_file_name: None,
                start_at: (!current.is_empty()).then(|| PathBuf::from(current)),
            },
            move |ui, dir| {
                let Some(dir) = dir else {
                    return;
                };
                let dir_string = dir.to_string_lossy().into_owned();
                settings_store_dir.update(|s| s.settings.export_directory.clone_from(&dir_string));
                ui.global::<ExportModel>().set_directory(dir_string.into());
            },
        );
    });

    let settings_store_template = settings_store.clone();
    ui.global::<ExportModel>()
        .on_filename_template_changed(move |text| {
            settings_store_template
                .update(|s| s.settings.export_filename_template = text.to_string());
        });

    preview::setup(ui, render_ctx);
}

/// Flips the tick of row `idx` of `ExportModel.fanout_presets`. The list is rebuilt each time
/// the dialog opens, so `idx` is a position in this list and not in the Lighting tab's.
fn setup_toggle_export_preset_selected_callback(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    ui.global::<ExportModel>()
        .on_toggle_preset_selected(move |idx: i32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Ok(idx) = usize::try_from(idx) else {
                return;
            };
            let model = ui.global::<ExportModel>().get_fanout_presets();
            if let Some(mut item) = model.row_data(idx) {
                item.selected = !item.selected;
                model.set_row_data(idx, item);
            }
            // The Simple view's note counts the ticked lightings.
            let ticked = model.iter().filter(|item| item.selected).count();
            ui.global::<ExportModel>()
                .set_fanout_selected_count(i32::try_from(ticked).unwrap_or(i32::MAX));
        });
}

#[cfg(test)]
mod close_tests;
#[cfg(test)]
mod list_tests;
#[cfg(test)]
mod probe_tests;
