//! The compute side of the pleochroma browser app, with no DOM and no Slint in it.
//!
//! Everything here builds and is tested natively, so the logic a Web Worker runs is checked
//! by `cargo test -p pleochroma-web-core` rather than only in a browser. [`host`] is built
//! natively only for its tests and with the feature `native-host`, against a stand-in for
//! the browser.
//!
//! - [`protocol`]: the messages between the page and its Workers ([`protocol::ToWorker`],
//!   [`protocol::FromWorker`]), postcard-encoded into a transferred `ArrayBuffer`, and
//!   the [`protocol::PROTOCOL_VERSION`] checked on `Init`.
//! - [`scene`]: [`scene::SceneSpec`], the plain-data description of a render scene, and
//!   [`scene::OwnedScene`], which builds exactly the scene the desktop builds for the
//!   same settings and lends out a `FrameScene`.
//! - [`render`]: the per-chunk CPU trace ([`render::handle_trace_chunk`]), the full-frame
//!   [`render::Accumulator`] and the [`render::ChunkPlanner`] that sizes chunks.
//! - [`render_lease`]: who holds the render pool besides the live view, and who waits.
//! - [`optical_export`]: the Optical Diagnostics export pass in bands -- the band plan of a
//!   picture larger than one diagnostic pass, its traced regions and the row composition.
//! - [`solve`]: [`solve::handle_solve`], the solve worker's job: a native-TOML design in,
//!   the solved masts, planes, status and warnings out.
//! - [`solve_error`]: [`solve_error::SolveError`], the typed reason a solve-role job
//!   produced no answer (superseded, cancelled, failed).
//! - [`display`]: pixels from an accumulation -- the live tone map, the settled
//!   denoise, the PNG export and its file name -- each the desktop's own call.
//! - [`settings`]: the persisted render settings and session payload, and
//!   [`settings::scene_spec`], which turns them into a [`scene::SceneSpec`] with the
//!   desktop's conversions.
//! - [`advanced_in_use`]: whether the render settings hold a value the Simple interface hides.
//! - [`concave_form`]: the Tier tab's concave form without the window -- tool mapping, blank
//!   draft, the stale-draft guard and the save.
//! - [`custom_material`]: the mobile app's custom-material form fields turned into a
//!   `GemMaterial` and the snapshot a design file stores for it.
//! - [`custom_material_store`]: the browser's stored custom-material library -- the JSON
//!   record, its lower-cased key, the catalogue build, the reserved-name renames, the save
//!   outcome and the `pleochroma` database store table.
//! - [`design_lighting`]: a design's own lighting in the browser -- the browser's render
//!   settings to and from `LightingValues`, the backdrop pill mapping and the lighting rig
//!   list the browser offers.
//! - [`design_state`]: the loaded design with its source, `[meta]`, attachments and the
//!   custom-material snapshots a save carries.
//! - [`still_queue`]: the browser's queue of still pictures -- the stored records, what each
//!   command does to them and the job list's view. No clock, storage or DOM.
//! - [`cut_slider`]: the toolbar's Cut slider without the window -- handle position, stored
//!   cutoff, label and the cutting-order `cut_steps` the planner is asked for.
//! - [`cutting_progress`]: loading and upgrading the browser's stored cutting marks.
//! - [`deep_summary`]: a finished Deep Solve as the tab shows it (verdict line, tier rows, the
//!   Pin check).
//! - [`solve_state`]: the last solve of the loaded design, stamped with its generation, and the
//!   rule that keeps it current after a step that only changed a finish.
//! - [`stone_tab`]: the inspector's Stone tab without the window -- the material card's texts.
//! - [`metrics_text`]: the Render tab's metrics HUD text -- the Zones line and the mini bar's
//!   shares.
//! - [`material_reference`]: the Material Reference dialog's table rows, Gem Data summary and
//!   details page, an adapter over the editor's shared view model.
//! - [`design_meta`]: the `.psdd` file's descriptive `[meta]` table as the page
//!   keeps and stamps it (ISO-8601 UTC time, UUID v4 from caller-supplied bytes).
//! - [`gpu_admission`]: the pure half of the GPU admission gate -- scene eligibility, the
//!   per-adapter record and key, the self-check scene.
//! - [`gpu_startup`]: the GPU start-up test's pure half -- what to do at page load, the
//!   progress of a run, and the sentence that says what the app renders with.
//! - [`gpu_ledger`]: the pool's book of full passes posted to the GPU Worker.
//! - [`guide`]: the guided walkthrough's tab-session state (open, step, collapsed,
//!   where the floating panel was dragged to).
//! - [`guide_event_log`]: the events a lesson step may wait for, remembered for the rest of the
//!   step (with the Deep Solve hand-off between two steps).
//! - [`guide_events`]: which tutorial events a change of the library query, the render panel's
//!   stone effects or the Auto list raises (a state compared before and after).
//! - [`guide_judge`]: a lesson step judged from state, and the web's reading of a step's stage.
//! - [`guide_perform`]: what a lesson's "Next does it for me" recipe becomes in the browser -- the
//!   page's own actions in order, or the gap that keeps the step's Skip Step button.
//! - [`guide_runner`]: the lesson runner's pure half -- the lessons the browser offers, a step as
//!   the panel renders it, the lock groups it leaves open, and a launch waiting for its design.
//! - [`tutorial_list`]: the tutorial browser's rows and progress line for a search.
//! - [`hdr`]: the browser's HDR limits and the render-worker count rule for a map.
//! - [`input`]: the size limits checked on a picked or dropped file before it is read.
//! - [`jobs`]: which Worker runs which job, and how jobs share a Worker (pure; the host's
//!   lanes follow it).
//! - [`open_route`]: what the Open picker offers and the design file's name (which loader
//!   a file goes to is `pleochroma_editor::files::InputFileKind::classify`).
//! - [`palette`]: the browser command palette's command table, the rows it lists for a query
//!   and the availability rules behind each command's reason.
//! - [`paths_gate`]: why a Design Paths job may not start now.
//! - [`pattern_route`]: the effects of one Color Pattern editor outcome -- the store a saved
//!   pattern goes to, the guide event raised after it, and the saved toast.
//! - [`sheet_download`]: PDF delivery, font warnings and the lesson event after a download.
//! - [`slider_gesture`]: which design a slider gesture belongs to.
//! - [`solid_refresh`]: the Solid and Diagram views' refresh decisions -- one solve per slow
//!   edit, and forgetting the previous design's stone after New, Open and Load.
//! - [`rows`]: the tier table's row ids, the driven-angle refusal, the schedule notes and
//!   the history labels (pure helpers of the page's editor).
//! - [`new_design`]: the New Design dialog's template path without the window.
//! - [`library_record`]: the design library's records, keys, errors and import plan.
//! - [`library_measure`]: reading a stored design back and measuring it for the library.
//! - [`library_view`]: the library screen without the window -- query, rows, metadata edit,
//!   import report, the file an entry opens from, `.psdd` export.
//! - [`plan_heads`]: what the Saved Plans list keeps of a stored plan beside its text.
//! - [`plan_names`]: the names of the browser's saved plans -- the free name an import takes and
//!   the refusal of a rename to a taken one.
//! - [`planner_library`]: the browser library as the Rough Planner reads it -- candidate ids,
//!   the library stamp and the saved-plan staleness view.
//! - [`planner_save`]: the browser Rough Planner's saved plan text -- the layouts on screen,
//!   the Crystal Axis rules and stone choices as they stand, and the rules they were planned
//!   with.
//! - [`material_pick`]: the browser's material picks -- the undoable edit a picked material
//!   makes, with the picked material's look switched on (or the left material's untouched
//!   look switched off) in the same undo step.
//! - [`storage_keys`]: the `pleochroma.<name>.v<n>` storage key builders.
//! - [`tab_state`]: the design name and unsaved flag, which belong to one tab
//!   (`sessionStorage`) rather than to the shared settings.
//! - [`tier_text`]: a text typed for one tier and not applied yet, such as the angle of the
//!   Tune view.
//! - [`typed_draft`]: a text typed into a field and not applied yet, with the thing it was
//!   typed for.
//! - [`typed_forms`]: what typed text and filled forms mean for the next action.
//! - [`interface_scale`]: the browser's interface scale -- Slint's scale factor, the window's
//!   physical size and the raster ratio, with only the device pixel ratio capped for rasters.
//! - [`worker`]: [`worker::WorkerHandler`], the whole message-handling state machine a
//!   Worker runs; the `pleochroma-web-compute` crate only moves bytes in and out of it.
//! - [`host`] (wasm32, or natively as above): the page-side pool, [`host::WorkerPool`] with
//!   its [`host::RenderPool`] and [`host::SolveClient`].

pub mod advanced_in_use;
#[macro_use]
mod checked_wire;
pub mod concave_form;
pub mod custom_material;
pub mod custom_material_store;
pub mod cut_slider;
pub mod cutting_progress;
pub mod deep_summary;
pub mod design_color;
pub mod design_lighting;
pub mod design_meta;
pub mod design_state;
pub mod display;
pub mod document_material;
pub mod gpu_admission;
pub mod gpu_ledger;
pub mod gpu_startup;
pub mod guide;
pub mod guide_event_log;
pub mod guide_events;
pub mod guide_judge;
pub mod guide_perform;
pub mod guide_runner;
pub mod hdr;
#[cfg(any(target_arch = "wasm32", feature = "native-host", test))]
pub mod host;
pub mod input;
pub mod interface_scale;
pub mod jobs;
pub mod library_measure;
pub mod library_record;
pub mod library_view;
pub mod material_apply;
pub mod material_pick;
pub mod material_reference;
pub mod metrics_text;
pub mod new_design;
pub mod open_route;
pub mod optical_export;
pub mod palette;
pub mod paths_gate;
pub mod pattern_route;
mod pattern_wire;
pub mod plan_heads;
pub mod plan_names;
pub mod planner_library;
pub mod planner_place;
pub mod planner_save;
pub mod protocol;
pub mod render;
pub mod render_lease;
pub mod rows;
pub mod scene;
pub mod settings;
pub mod sheet_download;
pub mod slider_gesture;
pub mod solid_refresh;
pub mod solve;
pub mod solve_error;
pub mod solve_state;
pub mod still_queue;
pub mod stone_tab;
pub mod storage_keys;
pub mod tab_state;
pub mod tier_text;
pub mod tutorial_list;
pub mod typed_draft;
pub mod typed_forms;
pub mod views_state;
pub mod worker;

/// Where the host finds the Worker script: the loader shim Trunk writes next to the
/// app for `apps/pleochroma-web/index.html`'s `data-type="worker"` link.
///
/// Trunk names worker outputs after the Cargo package, never with a content hash
/// (`trunk` 0.21's `hashed_wasm_base` skips hashing for `data-type="worker"`), and
/// `data-loader-shim` adds `<name>_loader.js`, a classic-worker script that runs
/// `importScripts("./pleochroma-web-compute.js")` and then instantiates
/// `./pleochroma-web-compute_bg.wasm`. The URL is relative, so it resolves against the
/// page and keeps working when the app is served from a sub-path.
pub const WORKER_LOADER_URL: &str = "./pleochroma-web-compute_loader.js";

/// Where the host finds the GPU Worker script: the loader shim Trunk writes for the
/// `pleochroma-web-gpu` worker link in `apps/pleochroma-web/index.html`.
pub const GPU_WORKER_LOADER_URL: &str = "./pleochroma-web-gpu_loader.js";
