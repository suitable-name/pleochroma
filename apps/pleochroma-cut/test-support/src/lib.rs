//! Internal test support of `pleochroma-cut`, shared by its test targets (dev-dependency only,
//! never published).
//!
//! It holds what does not need the app, listed here by purpose.
//!
//! - Reading sources and documents: [`app_source`], [`markdown`].
//! - The vertical design videos: [`series_table`], [`series_captions`], [`series_plan`],
//!   [`series_encode`], [`series_ass`], [`series_render`], [`video_publish`].
//! - The tutorial video harness: [`capture_files`], [`debug_model`], [`held_pointer`],
//!   [`pixel_signature`], [`section_folders`], [`library_verdicts`], [`library_wait`],
//!   [`recording_publish`] (the stage of a recording), [`video_numbering`] (the numbers of the
//!   videos), [`video_files`] (the names of the files on disk), [`video_frame`], [`drag_path`]
//!   (the path of one filmed drag), [`video_run`] (what a run refuses before it starts) and
//!   [`verify_steps`] (checking the recorded guide advances).
//! - Isolated verification for both capture targets: [`capture_verification`].
//! - The screenshot run: [`screens_gate`], [`shot_rules`], [`stall_watch`], [`screen_rect`]
//!   (the place of a second window in the picture and the scrolling and cropping arithmetic),
//!   and the tests of its PowerShell scripts.
//! - For tests: [`test_root`].
//! - The test programs with their own `main`: [`libtest_args`] (the options of `cargo test`)
//!   and [`skip`] (a test that cannot run on this machine).
//!
//! What drives the app lives in the app's own `harness_kit` module behind the `ui-harness`
//! feature, so this crate does not depend on `pleochroma-cut`.

pub mod app_source;
pub mod capture_files;
pub mod capture_verification;
pub mod debug_model;
pub mod drag_path;
pub mod held_pointer;
pub mod library_verdicts;
pub mod library_wait;
pub mod libtest_args;
pub mod markdown;
pub mod pixel_signature;
pub mod recording_publish;
pub mod screen_rect;
pub mod screens_gate;
pub mod section_folders;
pub mod series_ass;
pub mod series_captions;
pub mod series_encode;
pub mod series_plan;
pub mod series_render;
pub mod series_table;
pub mod shot_rules;
pub mod skip;
pub mod stall_watch;
pub mod test_root;
pub mod verify_steps;
pub mod video_files;
pub mod video_frame;
pub mod video_numbering;
pub mod video_publish;
pub mod video_run;

#[cfg(test)]
mod capture_files_tests;
#[cfg(test)]
mod crate_doc_tests;
#[cfg(test)]
mod debug_model_tests;
#[cfg(test)]
mod drag_path_tests;
#[cfg(test)]
mod library_verdicts_tests;
#[cfg(test)]
mod library_wait_tests;
#[cfg(test)]
mod pixel_signature_tests;
#[cfg(test)]
mod png_info_tests;
#[cfg(test)]
mod pwsh;
#[cfg(test)]
mod recording_publish_tests;
#[cfg(test)]
mod screen_rect_tests;
#[cfg(test)]
mod screens_gate_tests;
#[cfg(test)]
mod section_folders_tests;
#[cfg(test)]
mod series_captions_tests;
#[cfg(test)]
mod series_plan_tests;
#[cfg(test)]
mod series_render_tests;
#[cfg(test)]
mod series_table_tests;
#[cfg(test)]
mod shot_rules_tests;
#[cfg(test)]
mod stall_watch_tests;
#[cfg(test)]
mod ui_screens_tests;
#[cfg(test)]
mod video_files_tests;
#[cfg(test)]
mod video_frame_tests;
#[cfg(test)]
mod video_numbering_tests;
#[cfg(test)]
mod video_publish_tests;
#[cfg(test)]
mod video_run_tests;
