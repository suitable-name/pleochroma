//! The HDR map row of the Lighting tab: choose, load and clear.

use crate::{
    MainWindow, SettingsModel, ViewportModel,
    bridge::{
        remote::hdr_asset::MapUse,
        render_thread::RenderContext,
    },
    gui::{
        background::{Asked, Question},
        messages::MessageKind,
        render::{
            design_lighting::{Arrival, MapLine, last_map_path, show_map_line},
            hdr_decode::decode_chosen,
            map_choice::MapChoice,
        },
        render_jobs::view::session,
        show_toast,
    },
    settings::SettingsPersister,
};
use pleochroma::renderer::env_map::EnvironmentMap;
use slint::{ComponentHandle, SharedString};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// A map in use and its turn in degrees; `path` is `None` for the studio rig.
struct TurnedMap<'a> {
    path: Option<&'a str>,
    degrees: f32,
}

/// The turn a map loaded from `path` comes with: the map on screen keeps its turn, the map of the
/// normal lighting has the stored one, any other map starts unturned.
fn turn_for(path: &str, shown: &TurnedMap<'_>, normal: &TurnedMap<'_>) -> f32 {
    [shown, normal]
        .into_iter()
        .find(|map| map.path == Some(path))
        .map_or(0.0, |map| map.degrees)
}

/// The turn, in degrees, the map at `path` gets when it is loaded now. Ask before the map is shown.
fn turn_of_loaded(ctx: &Mutex<RenderContext>, store: &SettingsPersister, path: &str) -> f32 {
    // The session and the settings are asked before the context is locked.
    let (normal_path, normal_turn) = super::design_lighting::normal_map().unwrap_or_else(|| {
        let stored = store.snapshot().settings;
        (
            Some(stored.env_map_path).filter(|path| !path.is_empty()),
            stored.env_map_yaw_deg,
        )
    });
    let ctx = RenderContext::lock(ctx);
    let shown = TurnedMap {
        path: ctx.shown_env_source(),
        degrees: ctx.hdr_yaw.to_degrees().rem_euclid(360.0) + 0.0,
    };
    let normal = TurnedMap {
        path: normal_path.as_deref(),
        degrees: normal_turn,
    };
    let turn = turn_for(path, &shown, &normal);
    drop(ctx);
    turn
}

/// Stores the file of a newly loaded HDR map and the turn it came with. "Turns with the Camera"
/// stays as the cutter set it.
fn remember_loaded_map(settings_store: &SettingsPersister, path: &str, degrees: f32) {
    settings_store.update(|s| {
        path.clone_into(&mut s.settings.env_map_path);
        s.settings.env_map_yaw_deg = degrees;
    });
}

/// Takes the HDR map out of the lighting; a map still on its way is void too. Returns whether
/// one was in use. The caller clears the stored path.
pub(in crate::gui) fn drop_map(ui: &MainWindow, render_ctx: &Mutex<RenderContext>) -> bool {
    let was_in_use = {
        let mut ctx = RenderContext::lock(render_ctx);
        let was_in_use = ctx.loaded_env_source().is_some();
        ctx.clear_env_map();
        was_in_use
    };
    show_map_line(ui, MapLine::Studio);
    // Clearing is a choice too: a decode still on its way must not bring a map back.
    super::design_lighting::env_map_chosen();
    session::hdr_chosen(ui, false);
    was_in_use
}

/// Drops the loaded map and its saved path; the studio rig comes back.
fn clear_map(
    ui: &MainWindow,
    render_ctx: &Mutex<RenderContext>,
    settings_store: &SettingsPersister,
) {
    drop_map(ui, render_ctx);
    settings_store.update(|s| s.settings.env_map_path.clear());
    show_toast(
        ui,
        "Cleared the HDR map; back to the studio rig.",
        MessageKind::Info,
    );
}

fn load_map_for_view(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings: &Arc<SettingsPersister>,
    path: &str,
) {
    if !session::owns_view(ui) {
        load_map_off_thread(ui, render_ctx, settings, path);
        return;
    }
    let ctx = Arc::clone(render_ctx);
    let store = Arc::clone(settings);
    let source = path.to_owned();
    let queued = decode_chosen(
        ui,
        MapUse::JobView,
        path,
        || session::begin_hdr_choice(ui),
        move |ui, choice, result| {
            let Some(choice) = choice else {
                return;
            };
            if session::finish_hdr_choice(ui, &choice, result.is_ok()) {
                apply_map(ui, &ctx, &store, &source, result, Arrival::Newest);
            }
        },
    );
    if let Err(reason) = queued {
        show_toast(ui, &reason, MessageKind::Warning);
    }
}

/// The Load of a map while no render job's view shows. The decode runs on the HDR worker, and
/// its answer counts while it is the newest accepted choice ([`MapChoice`]). A request the
/// loader refuses changes nothing: a map still on its way arrives.
fn load_map_off_thread(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings: &Arc<SettingsPersister>,
    path: &str,
) {
    let ctx = Arc::clone(render_ctx);
    let store = Arc::clone(settings);
    let source = path.to_owned();
    let queued = decode_chosen(
        ui,
        MapUse::Choice,
        path,
        MapChoice::take,
        move |ui, choice, result| {
            choice.land(ui, move |ui, arrival| {
                apply_map(ui, &ctx, &store, &source, result, arrival);
            });
        },
    );
    if let Err(reason) = queued {
        show_toast(ui, &reason, MessageKind::Warning);
    }
}

fn apply_map(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &SettingsPersister,
    path: &str,
    result: Result<Arc<EnvironmentMap>, String>,
    arrival: Arrival,
) {
    let map = match result {
        Ok(map) => map,
        Err(error) => {
            show_toast(
                ui,
                &format!("Could not load the HDR map: {error}"),
                MessageKind::Error,
            );
            return;
        }
    };
    if arrival == Arrival::Covered {
        super::design_lighting::keep_loaded_map(ui, &map, path);
        show_toast(ui, super::design_lighting::MAP_LATER, MessageKind::Info);
        return;
    }
    let degrees = turn_of_loaded(render_ctx, settings_store, path);
    let line = MapLine::loaded(&map, path);
    remember_loaded_map(settings_store, path, degrees);
    let another = {
        let mut ctx = RenderContext::lock(render_ctx);
        let another = ctx.shown_env_source() != Some(path);
        ctx.set_env_map(map, path);
        ctx.hdr_yaw = degrees.to_radians();
        another
    };
    if another {
        // Another map comes with its own turn: a text typed for the old one is not meant for it.
        crate::gui::render::look_angles::drop_typed(ui, &[crate::LookAngle::MapRotation]);
    }
    ui.global::<SettingsModel>().set_env_map_yaw_deg(degrees);
    // Older than the latest opening: a saved lighting still being looked up wins over it.
    if arrival == Arrival::Newest {
        super::design_lighting::env_map_chosen();
    }
    let status = line.status(None);
    show_map_line(ui, line);
    show_toast(ui, &status, MessageKind::Info);
}

/// Wires the HDR map row of the Lighting tab: choose and clear.
pub(in crate::gui) fn setup_environment_map_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    // The cutter picks a .hdr file and it is loaded at once. A cancelled dialog changes nothing,
    // a map still on its way included.
    let ui_weak_choose = ui.as_weak();
    let render_ctx_choose = Arc::clone(render_ctx);
    let store_choose = Arc::clone(settings_store);
    let dialogs = Question::default();
    ui.global::<ViewportModel>().on_env_map_choose(move || {
        use crate::gui::pickers::pick;

        let Some(ui) = ui_weak_choose.upgrade() else {
            return;
        };
        let asked = dialogs.ask();
        let ctx = Arc::clone(&render_ctx_choose);
        let store = Arc::clone(&store_choose);
        pick(
            &ui,
            hdr_picker_request(&last_map_path()),
            move |ui, picked| {
                let Some(path) = picked_map(&asked, picked) else {
                    return;
                };
                load_map_for_view(ui, &ctx, &store, path.as_str());
            },
        );
    });

    // The clear button: the lighting rig comes back.
    let ui_weak_unload = ui.as_weak();
    let render_ctx_unload = Arc::clone(render_ctx);
    let store_unload = Arc::clone(settings_store);
    ui.global::<ViewportModel>().on_env_map_clear(move || {
        if let Some(ui) = ui_weak_unload.upgrade() {
            clear_map(&ui, &render_ctx_unload, &store_unload);
        }
    });
}

/// The file to load when a dialog closes: none after a cancel, and none when a newer dialog was
/// opened.
fn picked_map(asked: &Asked, picked: Option<PathBuf>) -> Option<SharedString> {
    picked
        .filter(|_| asked.still_wanted())
        .map(|path| path.display().to_string().into())
}

/// The file picker request for a Radiance `.hdr` map: the only format
/// `EnvironmentMap::from_hdr_file` decodes. `current` is the file of the map chosen last; the
/// dialog opens in its folder.
fn hdr_picker_request(current: &str) -> crate::gui::pickers::PickerRequest {
    use crate::gui::pickers::{PickerFilter, PickerKind, PickerRequest};

    PickerRequest {
        kind: PickerKind::OpenFile,
        title: None,
        filters: vec![PickerFilter {
            label: "Radiance HDR".to_string(),
            extensions: vec!["hdr".to_string()],
        }],
        default_file_name: None,
        start_at: Some(PathBuf::from(current)),
    }
}

#[cfg(test)]
mod tests;
