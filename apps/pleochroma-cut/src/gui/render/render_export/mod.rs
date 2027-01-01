//! The high-resolution export flow.
//!
//! One press reads the dialog once and checks it ([`request`]), and holds the dialog until its
//! pictures are started, stored or refused ([`claim`]). Then the export folder is asked for when
//! none is set, the HDR map files are looked at ([`map_files`]), the finished stone is prepared,
//! and a `SceneSnapshot` is captured that does not depend on the live viewport's size and
//! accumulation buffer. It is fanned out into the current view plus one picture per ticked
//! lighting ([`preset_maps`]); [`queue`] runs them one at a time and names each file through the
//! template.
//!
//! Split into [`claim`] (who holds the dialog), [`request`] (what one press takes from the
//! dialog), [`export_folder`] (whether a folder has to be asked for), [`map_files`] (what the disk says about the HDR maps), [`preset_maps`] (the
//! pictures and their maps), [`queue`] (the `ExportQueue`/`ExportJob` engine and its pure
//! scene-transform helpers), [`stone_measures`] (what the lightings need of the stone, measured
//! on a worker), [`wiring`] (the Slint callback registrations) and [`advanced`] (the Simple
//! view's note about hidden settings).
//!
//! Jobs run sequentially: the GPU backend is one shared adapter, so two exports would serialize
//! on it anyway. One job at a time also keeps the state simple: a single `ExportHandle` is the
//! current one for cancel, and one set of export state (`export_active_count`, the preview) is
//! live. The cost is wall-clock time; [`queue::ExportQueue`] reports progress across the whole
//! queue so that the time does not look like a stall.
//!
//! `ExportQueue` lives behind `Arc<Mutex<_>>`, not `Rc<RefCell<_>>`: `spawn_export`'s
//! `on_progress`/`on_done` closures must be `Send` (captured by the export worker's
//! `thread::spawn`, even though actually invoked back on the UI thread via
//! `upgrade_in_event_loop`), so anything they capture must be `Send` too. Every field
//! `ExportQueue` holds (paths, strings, `SceneSnapshot`s, `ExportHandle`) already is.

mod advanced;
pub(in crate::gui) mod claim;
mod export_folder;
pub(in crate::gui) mod map_files;
pub(in crate::gui) mod preset_maps;
#[cfg(test)]
mod preset_maps_tests;
// `pub(in crate::gui)`: the render job queue (`gui::render_jobs`) reuses the export's
// folder resolution, fan-out, naming and scene helpers instead of copying them.
pub(in crate::gui) mod queue;
pub(in crate::gui) mod request;
pub(in crate::gui) mod stone_measures;
#[cfg(test)]
mod test_presets;
pub(in crate::gui) mod wiring;

pub(in crate::gui) use export_folder::chosen_export_dir;
pub(in crate::gui) use wiring::setup_render_export_callbacks;
