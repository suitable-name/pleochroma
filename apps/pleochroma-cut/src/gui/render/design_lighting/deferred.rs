//! A map or a saved lighting the cutter asked for before a design opened, landing after it.
//!
//! The design's saved lighting is not covered and the choice is not lost: it becomes the
//! normal lighting (the settings file and what the restore puts back), and shows when the
//! design's lighting is left. The saved map the start is still decoding waits with the normal
//! lighting in the same way, and its answer goes into it ([`keep_saved_map`]).

use crate::gui::messages::MessageKind;
use super::{
    Arc, EnvironmentMap, LightingValues, MainWindow, MapLine, Normal, SESSION, disk_pin, handles,
    job_view::job_view_pin, override_active, show_map_line, show_toast, shown_map_line,
    write_lighting_into,
};
use crate::gui::render::preset_outcome::apply_outcome;

/// Said when a loaded map waits behind a design's lighting.
pub(in crate::gui) const MAP_LATER: &str =
    "The map you just loaded shows when you leave this design's lighting.";
/// [`MAP_LATER`] for a saved lighting.
const LIGHTING_LATER: &str =
    "The saved lighting you just applied shows when you leave this design's lighting.";

/// How an answer that lands now stands to the designs opened since it was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gui) enum Arrival {
    /// No design opened since: it is the newest choice.
    Newest,
    /// A design opened since and no design lighting shows (the design has none, or it is
    /// still being looked up): it is shown, and the lookup still decides for the design.
    Uncovered,
    /// A design opened since and a design's lighting shows: it must not be covered.
    Covered,
}

/// The number of the latest design opening, taken when the cutter asks for something that
/// lands later.
pub(in crate::gui) fn opening_mark() -> u64 {
    super::numbers::read().openings
}

/// Counts a design opening.
pub(super) fn note_opening() {
    super::numbers::change(|numbers| numbers.openings = numbers.openings.wrapping_add(1));
}

/// [`Arrival`] of an answer asked for at [`opening_mark`] `asked`.
pub(in crate::gui) fn arrival_of(asked: u64) -> Arrival {
    if opening_mark() == asked {
        Arrival::Newest
    } else if override_active() {
        Arrival::Covered
    } else {
        Arrival::Uncovered
    }
}

/// Changes the remembered normal lighting, writes it to the settings (and the disk pin) and
/// says in the status line that it waits.
fn change_normal(ui: &MainWindow, note: &'static str, change: impl FnOnce(&mut Normal)) {
    let Some(handles) = handles() else {
        return;
    };
    let changed = SESSION.with_mut(|session| {
        let normal = session.normal.as_mut()?;
        change(normal);
        normal.later = Some(note);
        let pin = session.job_pins.as_ref().map_or_else(
            || disk_pin(&normal.values),
            |pins| job_view_pin(&normal.values, pins),
        );
        Some((normal.values.clone(), pin))
    });
    let Some((values, pin)) = changed else {
        return;
    };
    handles.settings_store.set_disk_override(Some(pin));
    handles
        .settings_store
        .update(|file| write_lighting_into(&values, &mut file.settings));
    show_map_line(ui, shown_map_line());
}

/// Makes the loaded `map` from `path` the normal lighting's map without showing it. A
/// different map starts unturned, as a Load does.
pub(in crate::gui) fn keep_loaded_map(ui: &MainWindow, map: &Arc<EnvironmentMap>, path: &str) {
    change_normal(ui, MAP_LATER, |normal| {
        if normal.values.env_map_path.as_deref() != Some(path) {
            normal.values.env_map_yaw_deg = 0.0;
        }
        normal.values.env_map_path = Some(path.to_owned());
        normal.env_map = Some(Arc::clone(map));
        normal.env_source = Some(Arc::from(path));
        normal.map_line = MapLine::loaded(map, path);
        normal.awaited_map = None;
    });
}

/// Puts the start's answer for the saved map `path` into the remembered normal lighting, when
/// that lighting waits for it. Nothing changes on screen.
#[must_use]
pub(in crate::gui) fn keep_saved_map(
    path: &str,
    answer: &Result<Arc<EnvironmentMap>, String>,
) -> bool {
    SESSION.with_mut(|session| {
        let Some(normal) = session
            .normal
            .as_mut()
            .filter(|normal| normal.awaited_map.as_deref() == Some(path))
        else {
            return false;
        };
        normal.awaited_map = None;
        match answer {
            Ok(map) => {
                normal.env_map = Some(Arc::clone(map));
                normal.env_source = Some(Arc::from(path));
                normal.map_line = MapLine::loaded(map, path);
            }
            Err(reason) => {
                normal.map_line = MapLine::Remark(
                    crate::gui::startup_settings::saved_hdr_failure_status(reason),
                );
            }
        }
        true
    })
}

/// Makes the applied saved lighting `values` (called `name`, naming the map file `path`) the
/// normal lighting without showing it, and says so. A map that could not be loaded (`result`
/// is the reason) keeps the normal map, its turn and its camera switch.
pub(in crate::gui) fn keep_applied_preset(
    ui: &MainWindow,
    name: &str,
    values: &LightingValues,
    path: Option<&str>,
    result: Option<&Result<Arc<EnvironmentMap>, String>>,
) {
    let map = match (result, path) {
        (Some(Ok(map)), Some(path)) => Some((map, path)),
        _ => None,
    };
    keep_preset(ui, values, map);
    if matches!(result, Some(Err(_))) {
        let (text, kind) = apply_outcome(name, result);
        show_toast(ui, &text, kind);
    } else {
        show_toast(ui, LIGHTING_LATER, MessageKind::Info);
    }
}

/// The normal lighting half of [`keep_applied_preset`]. A lighting without a usable map keeps
/// the normal map, and so a wait for the start's saved map.
pub(super) fn keep_preset(
    ui: &MainWindow,
    values: &LightingValues,
    map: Option<(&Arc<EnvironmentMap>, &str)>,
) {
    change_normal(ui, LIGHTING_LATER, |normal| {
        let mut kept = values.clone();
        if let Some((map, path)) = map {
            normal.env_map = Some(Arc::clone(map));
            normal.env_source = Some(Arc::from(path));
            normal.map_line = MapLine::loaded(map, path);
            normal.awaited_map = None;
        } else {
            kept.env_map_path.clone_from(&normal.values.env_map_path);
            kept.env_map_yaw_deg = normal.values.env_map_yaw_deg;
            kept.env_map_follows_camera = normal.values.env_map_follows_camera;
        }
        normal.values = kept;
    });
}
