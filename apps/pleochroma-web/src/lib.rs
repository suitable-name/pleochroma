//! Browser build of `pleochroma`.
//!
//! It opens a faceting design (a self-contained `.psdd`
//! file, `.asc`, `.gem` or `.gcs`), keeps it in the shared
//! `pleochroma_editor::EditorSession`, and saves it back as a browser download. See
//! `README.md` for what works in the browser.
//!
//! # Modules
//!
//! - `app`: the one `app::state::WebApp` (in an `Rc<RefCell<..>>`), the entry
//!   point, callback wiring, the `push_*` UI refresh, persistence to
//!   `sessionStorage`, the solve (tiny designs on the page, the rest in the solve
//!   Worker), diagnostics.
//! - `io`: file input (picker + drag-and-drop), per-kind loaders, the HDR cap, and
//!   file output (`Blob` downloads).
//! - `render`: the CPU-worker live render loop, its settings panel, the PNG export, the
//!   still-picture queue of the Paths cards (`stills`) and the viewport-size tracking.
//! - `workers`: the one lazily created Worker pool (render Workers + solve Worker, and
//!   the analysis Worker on first use).
//! - `library`: the Library screen -- the designs kept in the browser (`IndexedDB`),
//!   their Solid-raster thumbnails, search, the detail pane, Import Designs, Save to Library
//!   and Export `.psdd`.
//! - `planner`: the Rough Planner screen -- the rough model, its step cards, Plan Settings and
//!   the Plan run on the planner lane of the Worker pool.
//! - `metrics`: the Render tab's gemological-metrics HUD and the Tilt Performance dialog,
//!   both computed in the analysis Worker.
//! - `figures`: the figures jobs on the figures Worker -- the Baseline card and trial
//!   scores, "Measure the Pattern" and the compare strip -- submitted through the pool's
//!   lanes.
//! - `views`: the Solid and Diagram tabs.
//! - `editor`: the CAD panels of the Design dock -- the tier table, its command bar and
//!   editing actions, and the unsaved-changes dialog.
//! - `platform`: everything the app asks of the browser, with a native half for the page
//!   tests.
//! - `harness` (feature `ui-harness`): a browser and its pages for the page tests
//!   (`tests/page`).
//!
//! # When the app is built
//!
//! For `wasm32`, where it runs, and natively with the feature `ui-harness`, where its page
//! tests drive it. A native build without the feature compiles to nothing, so
//! `cargo check --workspace` on a native host costs the desktop apps nothing.

#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
mod app;
#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
mod editor;
#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
mod figures;
#[cfg(all(feature = "ui-harness", not(target_arch = "wasm32")))]
pub mod harness;
#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
mod io;
#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
mod library;
#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
mod metrics;
#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
mod planner;
#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
mod platform;
#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
mod render;
#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
mod storage;
#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
mod views;
#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
mod workers;

// The still-picture queue's request and tag types.
#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
pub use render::stills::{PicKind, StillRequest, StillTag};

// Must run in the crate root: it `include!`s build.rs's generated module.
#[cfg(any(target_arch = "wasm32", feature = "ui-harness"))]
slint::include_modules!();
