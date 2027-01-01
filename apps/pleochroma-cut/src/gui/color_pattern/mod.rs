//! Color patterns for individual stones and custom materials.
//!
//! Stone sessions apply through a guarded editor callback: design overrides are undoable and
//! saved in native files, while library-preview overrides belong only to the current view.
//! Neither route changes a material preset or requires a custom material.
//!
//! * [`store`] is the vault storage of patterns: the pattern of a material, the presets, and the
//!   base color the material dialog writes back. A pattern is stored beside the material's
//!   resolved zones (`material_zoning`), so the renderer keeps reading the zones it always read;
//!   the pattern is the editable form of the same colors.
//! * The rules (the editing session, its history, edits, colors, pictures and sentences) are
//!   `pleochroma_editor::color_pattern`, shared with the browser.
//! * The window: `session.rs` (the desktop's part of the session and the per-window host slot),
//!   `colors.rs` (the solve worker), `variants.rs` (the saved color variants from the vault),
//!   `view.rs` (session to window), `gallery.rs` (the "Start From..." tiles), `picker.rs` (the
//!   color picker), `preview.rs` (the stage:
//!   pictures, inset, handles), `preview/stage.rs` (what each view of the stage shows),
//!   `preview/worker.rs` (the threads of the stage), `preview/design_render.rs` (the Stone
//!   render itself), `stage_painter.rs` (the slice and rod pictures on workers, newest request
//!   of a place wins), `pictures.rs` (the picker's and gallery's pictures on a worker),
//!   `render_caches.rs` (the one solved stone the render and the outline share, and the
//!   render's mesh), `actions.rs` (what the callbacks do), `gallery_actions.rs` (the gallery and
//!   preset callbacks), `pointer_actions.rs` (the stage's pointer gestures), `rename.rs` (the
//!   name field of a layer), `wiring.rs` (the
//!   window and its callbacks), `save.rs` (storing to the material or the stone), `stone.rs`
//!   (opening the editor on one stone), `entry.rs` and `present.rs` (the material dialog's
//!   section), `context.rs` (the render context after a store), and `harness.rs` (the seams of
//!   the UI harness).
//! * `follow_stone.rs` gives the open session the design on view and follows the stone when
//!   the main window moves on.
//! * [`follow`] is "Follows Crystal Axis": the zones of a pattern with that axis mode are turned
//!   to the stone's axis wherever the application resolves them.

mod actions;
mod colors;
mod context;
mod entry;
pub mod follow;
mod follow_stone;
mod gallery;
mod gallery_actions;
#[cfg(feature = "ui-harness")]
mod harness;
mod picker;
mod pictures;
mod pointer_actions;
mod present;
mod preview;
mod rename;
mod render_caches;
mod save;
mod session;
mod stage_painter;
mod stone;
mod store;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod test_host;
mod variants;
mod view;
mod wiring;

pub use entry::setup_pattern_callbacks;
pub use follow_stone::stone_on_view_moved;
#[cfg(feature = "ui-harness")]
pub use harness::{harness_render_requests, harness_second_drafts};
pub use present::{StoredSection, present_section, read_section};
pub use stone::open_stone_pattern;
pub use store::*;
pub use variants::{saved_zone_variants, zone_variants};
pub use wiring::{backdrop_changed, close_window};
pub(in crate::gui) use wiring::work_at_risk;
#[cfg(feature = "ui-harness")]
pub use wiring::{harness_open, harness_window};
