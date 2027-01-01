//! The HDR maps the presets of a fan-out name, decoded lazily and one at a time.
//!
//! A fan-out export (and "Add to Queue") lights one picture per checked preset. A preset that
//! names an HDR map needs it decoded before its picture renders. The decode must not run on the
//! UI thread, and a map that fails must not leave the base capture's environment in the
//! picture named after the preset. So:
//!
//! - the fan-out only lays each picture out ([`fan_out_jobs`]) and records the map it still needs
//!   ([`ExportJob::pending_map`], a canonical path key, so two spellings of one file are one
//!   map). A file that is missing or is no file refuses its picture at once, before anything is
//!   decoded. What the disk says about the files comes in as [`MapFiles`], looked up on a
//!   thread of its own, so nothing here but the decode touches the disk;
//! - the map is decoded right before its picture renders or is stored ([`next_step`]), on a
//!   lane of its own ([`decode_map`]) and never on the UI thread;
//! - one decoded map stays resident while a later picture still names the same file
//!   ([`Residency`]) and is released after the last one that needs it, so at most one preset map
//!   is held beyond the picture being rendered;
//! - a map that fails refuses ITS picture only, under its own name, and never lights it with
//!   another map; the queue goes on.
//!
//! A lighting that names the file on screen gets the map on screen: `hdr_asset` decodes a file
//! only when nobody holds the map of its present content.

use super::{
    map_files::MapFiles,
    queue::{ExportJob, apply_preset_to_scene},
    stone_measures::StoneMeasures,
};
use crate::{
    MainWindow,
    bridge::{export_thread::SceneSnapshot, render_thread::load_env_map},
    gui::{
        background::{self, Lost, OrderedWorker, Reply},
        window_local::window_local,
    },
    settings::LightingPreset as SavedLightingPreset,
};
use pleochroma::renderer::env_map::EnvironmentMap;
use std::{collections::VecDeque, sync::Arc};

/// One decoded map, or why it could not be decoded.
pub(in crate::gui) type MapResult = Result<Arc<EnvironmentMap>, String>;

/// The map a picture still has to decode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::gui) struct PendingMap {
    /// The path as the preset names it, which is what gets decoded.
    pub(in crate::gui) path: String,
    /// The canonical path: pictures with equal keys share one decode.
    pub(in crate::gui) key: String,
}

/// The one decoded preset map kept for pictures still to come.
///
/// It keeps a map alive between two pictures that use it, when nobody else does.
#[derive(Default)]
pub(in crate::gui) struct Residency {
    resident: Option<(String, Arc<EnvironmentMap>)>,
}

impl Residency {
    /// The key of the map held, if one is.
    #[cfg(test)]
    #[must_use]
    pub(in crate::gui) fn key(&self) -> Option<&str> {
        self.resident.as_ref().map(|(key, _)| key.as_str())
    }
}

/// The HDR map path `preset` names once its values are sanitised, as the scene overlay reads it.
pub(in crate::gui) fn map_path(preset: &SavedLightingPreset) -> Option<String> {
    preset.values().sanitised().env_map_path
}

/// The jobs of a fan-out: the base picture first, then one per preset of `presets`, laid out
/// but with no HDR map decoded. A preset whose map file `files` calls no map becomes a refused
/// job (the base scene under its name, with the reason) and never a picture in another
/// environment.
pub(in crate::gui) fn fan_out_jobs(
    base_scene: &SceneSnapshot,
    presets: &[SavedLightingPreset],
    mesh_bounding_radius: f64,
    aspect: f32,
    files: &MapFiles,
    measures: &StoneMeasures,
) -> VecDeque<ExportJob> {
    let mut jobs = VecDeque::with_capacity(1 + presets.len());
    jobs.push_back(ExportJob::ready(base_scene.clone(), String::new()));
    for preset in presets {
        let pending = map_path(preset)
            .map(|path| {
                files.pending(&path).map_err(|error| {
                    format!("its HDR map {path} could not be loaded: {error}")
                })
            })
            .transpose();
        let pending_map = match pending {
            Ok(pending_map) => pending_map,
            Err(reason) => {
                jobs.push_back(ExportJob {
                    scene: base_scene.clone(),
                    preset_label: preset.name.clone(),
                    refusal: Some(reason),
                    pending_map: None,
                });
                continue;
            }
        };
        jobs.push_back(ExportJob {
            scene: apply_preset_to_scene(
                base_scene.clone(),
                preset,
                mesh_bounding_radius,
                aspect,
                measures,
            ),
            preset_label: preset.name.clone(),
            refusal: None,
            pending_map,
        });
    }
    jobs
}

/// What to do with the next picture.
pub(in crate::gui) enum Step {
    /// It needs no decode: no map, a refused picture, or the map was held.
    Ready(ExportJob),
    /// Its map has to be decoded; `needed_later` is handed to [`land`].
    Decode {
        /// The picture whose map is missing.
        job: ExportJob,
        /// The path to decode, as the preset names it.
        path: String,
        /// Whether a later picture names the same file.
        needed_later: bool,
    },
}

/// Takes the next picture of `jobs`; `None` when none is left.
///
/// A picture whose file is the resident one gets that map. Any other map to decode releases
/// the resident one first.
pub(in crate::gui) fn next_step(
    jobs: &mut VecDeque<ExportJob>,
    residency: &mut Residency,
) -> Option<Step> {
    let mut job = jobs.pop_front()?;
    let Some(pending) = job.pending_map.clone() else {
        return Some(Step::Ready(job));
    };
    let needed_later = jobs
        .iter()
        .any(|later| later.map_key() == Some(pending.key.as_str()));
    let hit = residency
        .resident
        .as_ref()
        .filter(|(key, _)| *key == pending.key)
        .map(|(_, map)| Arc::clone(map));
    if let Some(map) = hit {
        give(residency, &mut job, map, &pending.key, needed_later);
        return Some(Step::Ready(job));
    }
    // The old map is released before the next one is decoded: one at a time.
    residency.resident = None;
    Some(Step::Decode {
        job,
        path: pending.path,
        needed_later,
    })
}

/// A decode answer lands for `job`: its map, or its refusal under its own name.
pub(in crate::gui) fn land(
    residency: &mut Residency,
    job: &mut ExportJob,
    result: MapResult,
    needed_later: bool,
) {
    let Some(pending) = job.pending_map.clone() else {
        return;
    };
    match result {
        Ok(map) => give(residency, job, map, &pending.key, needed_later),
        Err(error) => {
            job.refusal = Some(format!(
                "its HDR map {} could not be loaded: {error}",
                pending.path
            ));
            job.pending_map = None;
        }
    }
}

/// Hands `map` to the picture and keeps it resident only while a later picture needs it.
fn give(
    residency: &mut Residency,
    job: &mut ExportJob,
    map: Arc<EnvironmentMap>,
    key: &str,
    needed_later: bool,
) {
    job.scene.env_map = Some(Arc::clone(&map));
    job.pending_map = None;
    residency.resident = needed_later.then(|| (key.to_owned(), map));
}

/// The lane that decodes the maps of exported and queued pictures, in the order asked.
pub(super) struct MapLane(OrderedWorker);

impl Default for MapLane {
    fn default() -> Self {
        Self(OrderedWorker::new("export-maps"))
    }
}

impl MapLane {
    /// Queues the decode of `path`; `reply` is answered with it.
    pub(super) fn submit(&self, reply: Reply<MapResult>, path: String) {
        self.0.submit(reply, move || load_env_map(&path));
    }
}

window_local! {
    /// A worker; it starts again with the next map.
    static MAP_LANE: MapLane, holds: |_| false;
}

/// Decodes `path` off the window thread; `done` runs on it, exactly once while the window
/// lives.
pub(in crate::gui) fn decode_map(
    ui: &MainWindow,
    path: String,
    done: impl FnOnce(&MainWindow, MapResult) + 'static,
) {
    let reply = Reply::expect(ui, move |ui: &MainWindow, answer| done(ui, decoded(answer)));
    MAP_LANE.with(|lane| lane.submit(reply, path));
}

/// The two error levels of a decode as one: a lost worker is a sentence too.
pub(super) fn decoded(answer: Result<MapResult, Lost>) -> MapResult {
    background::settled(answer, "The HDR map could not be loaded")
}
