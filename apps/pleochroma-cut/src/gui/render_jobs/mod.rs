//! Render jobs: a frozen description of one still picture or one tilt video, rendered
//! later by the queue or by a script.
//!
//! The Slint-free core. The job file, the state machine, ordering, name reservation and the
//! script writer live in the shared crate `pleochroma-render-jobs`; what needs the renderer
//! lives here:
//!
//! - [`convert`]: the live app's types (`SceneSnapshot`, `RemoteSelection`, `ColorSpace`)
//!   to and from the job file, and the HDR map check;
//! - [`execute`]: the one executor that renders a job. A still is `run_export_tapped`; a tilt
//!   video is the direct export's frame loop, made resumable;
//! - [`headless`]: the public entry point `pleochroma-cli` calls, with no window;
//! - [`video_revision`]: what the frames of a video depend on; another revision renders them
//!   again.
//!
//! The queue and its window are built on those:
//!
//! - [`controller`]: starts jobs one at a time, follows them, applies the row commands and
//!   the close guard;
//! - [`rows`]: each database row handed to the shared row rules
//!   (`pleochroma_render_jobs::rows`), which give the Jobs window's texts and button flags;
//! - [`wiring`]: the callbacks of `RenderJobsModel` and writing the data into it;
//! - [`capture_still`] and [`capture_video`]: "Add to Queue" in the export dialog and the
//!   tilt video section;
//! - `add`: appends new jobs to the queue under free names, all or none;
//! - `job_summary`: the line that says what a job renders;
//! - [`script_export`]: the script folder for `pleochroma-cli`, written on a background thread;
//! - [`edit`]: Edit Render Job, Duplicate and Copy to Materials;
//! - [`view`]: Load Job View and Update Job from This View;
//! - [`check_set`]: queues the material check set, stills of the open design in several
//!   materials and lights;
//! - [`tray_notice`]: what is said when a stored job loses Stone Shadow or Tray Reflection.

pub mod headless;
mod job_summary;

mod add;
mod capture_still;
mod capture_video;
pub(in crate::gui) mod check_set;
pub(crate) mod controller;
pub(crate) mod convert;
pub(in crate::gui) mod edit;
pub(crate) mod execute;
mod rows;
mod script_export;
mod tray_notice;
mod video_revision;
pub(in crate::gui) mod view;
mod wiring;

pub(crate) use controller::stop_for_app_close;
pub(in crate::gui) use controller::work_at_risk;
pub(crate) use wiring::setup_render_jobs;

/// The script export that closing the app would lose, as a sentence.
pub(in crate::gui) fn script_work_at_risk(ui: &crate::MainWindow) -> Option<String> {
    use slint::ComponentHandle as _;
    script_export::risk_text(ui.global::<crate::RenderJobsModel>().get_script_phase())
}

#[cfg(test)]
mod estimator_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_check_set;
#[cfg(test)]
mod tests_freeze;
#[cfg(test)]
mod tests_hdr_exposure;
#[cfg(test)]
mod ui_tests;
