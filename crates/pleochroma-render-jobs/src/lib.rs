//! Render jobs for Pleochroma.
//!
//! A render job is a frozen description of one still picture or one tilt video: the
//! fully resolved scene (material, facet planes, lighting, camera), the export
//! settings and the place the result goes. It is a plain JSON file (`*.job.json`).
//!
//! This crate holds everything about jobs that does not need a window, a database or a
//! renderer:
//!
//! - `job`: the job file types and their validation;
//! - `codec`: job file text to and from `RenderJobFile`, with a format-version check;
//! - [`edit`]: editing a job, and what saving the edit does to its row;
//! - [`state`]: the job state machine and what each row command does;
//! - [`order`]: queue ordering and the next job to run;
//! - [`paths`]: collision-free output names, job file names and the frame folder marker;
//! - `script`: the `.sh` and `.ps1` script writer and its quoting rules;
//! - [`run`]: the progress and outcome types, what a finished run leaves behind, and the
//!   progress line formatting;
//! - [`names`]: the labels and summary lines of jobs;
//! - [`rows`]: every text and button of a job list row, the queue line and the header chip;
//! - [`tilt`]: the one definition of which angles a tilt video visits and how many frames
//!   that makes;
//! - [`job_view`]: the banner texts of a job's view in the live picture and how it ends.
//!
//! It is used by the desktop render queue (`pleochroma-cut`), by the command-line
//! renderer (`pleochroma-cli render` and `pleochroma-cli tilt-video`) and by the browser
//! app's still queue (`pleochroma-web-core`). It stays pure (no Slint, no vault, no I/O) so
//! that they share one definition of the job file, the state rules and the script text.
//!
//! # Features
//!
//! `files` (on by default) holds everything about the job file: `job`, `codec`, `script` and
//! the editing of a job file. Without it the crate has no dependency.

#[cfg(feature = "files")]
pub mod codec;
pub mod edit;
#[cfg(feature = "files")]
mod format;
#[cfg(feature = "files")]
pub mod job;
pub mod job_view;
pub mod names;
mod num;
pub mod order;
pub mod paths;
pub mod rows;
pub mod run;
#[cfg(feature = "files")]
pub mod script;
pub mod state;
pub mod tilt;

#[cfg(test)]
mod doc_facts_tests;

#[cfg(feature = "files")]
pub use codec::{JobFileError, from_text, to_text};
#[cfg(feature = "files")]
pub use job::{
    ComputeChoice, JobColorSpace, JobKind, LocalEngines, RenderJobFile, StillJob, TiltVideoJob,
    TransferChoice, format_for,
};
pub use run::{FailureKind, JobOutcome, JobProgress, JobSink, JobStage};
pub use state::JobState;
