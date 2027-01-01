//! The files of one job and the state file's text.
//!
//! ```text
//! <id>.job.json     the frozen job, written once
//! <id>.state.json   owner, state, progress, timestamps, note -- rewritten on every change
//! <id>.removing.json  the state file of a job being deleted, renamed (see `cleanup`)
//! <id>.hdr          the HDR map of a job lit by one (a hard link or a copy of the cache file)
//! <id>.png          the result, once the job is done
//! <id>.acc          the checkpoint of a job that was rendering (the sum of its samples so far)
//! ```
//!
//! A state file carries a `format`: [`STATE_FORMAT`] is what this build writes and
//! [`OLDEST_STATE_FORMAT`] the oldest it still reads. A number above [`STATE_FORMAT`] is a file
//! of a newer build ([`StateReadError::Newer`]); the store is then refused, never rewritten.

use super::{
    JobError,
    losses::{CheckpointLoss, losses_from_value, losses_to_value},
};
use crate::blocks::atomic_write::write_atomic;
use pleochroma_net::messages::{JobId, job_id_hex};
use pleochroma_render_jobs::{JobState, job::JOB_FILE_SUFFIX};
use serde_json::Value;
use std::path::Path;

/// The suffix of a job's state file.
pub(super) const STATE_SUFFIX: &str = ".state.json";
/// The suffix of the state file of a job being deleted (see `cleanup`).
pub(super) const REMOVING_SUFFIX: &str = ".removing.json";
/// The suffix of a job's result.
pub(super) const RESULT_SUFFIX: &str = ".png";
/// The suffix of the HDR map a job owns.
pub(super) const ASSET_SUFFIX: &str = ".hdr";
/// The suffix of the checkpoint of a job that was rendering (see `checkpoint`).
pub(super) const CHECKPOINT_SUFFIX: &str = ".acc";
/// The state file format this build writes. Format 2 marks the lit-tray backdrop, so older
/// builds refuse the store rather than replay it with the wrong backdrop.
pub(super) const STATE_FORMAT: u64 = 2;
/// The oldest state format still read. Its job file has no `scene_backdrop_model` marker, so
/// reading it (`from_text`) converts the card backdrop level to the tray.
pub(super) const OLDEST_STATE_FORMAT: u64 = 1;

/// What the store keeps in memory (and in the state file) about one job.
#[derive(Debug, Clone)]
pub(super) struct Record {
    pub(super) owner: String,
    pub(super) state: JobState,
    pub(super) samples_done: u32,
    pub(super) samples_total: u32,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) label: String,
    pub(super) created_unix: i64,
    pub(super) finished_unix: Option<i64>,
    pub(super) result_len: Option<u32>,
    pub(super) note: String,
    /// The size of the job's own HDR map file (`0` for a job without one). Not in the state
    /// file: recovery reads it from the file.
    pub(super) asset_len: u64,
    /// The size of a picture on disk that was never published and could not be removed. Not
    /// in the state file: recovery reads it from the file.
    pub(super) unpublished_len: u64,
    /// The job is being deleted. A deletion says so by renaming the state file (see
    /// `cleanup`); the field is written into a state file only for a submission that could
    /// not take its files back, and a file without it is not being deleted.
    pub(super) removing: bool,
    /// The ended job left a file behind that is still to be removed. Not in the state file:
    /// recovery tries the removal again.
    pub(super) leftover: bool,
    /// The pixels the checkpoints of this job are missing light in (see `losses`). A state
    /// file without the field has none.
    pub(super) checkpoint_losses: Vec<CheckpointLoss>,
}

impl Record {
    /// The bytes this job holds in the store: its picture and its HDR map.
    pub(super) fn stored_bytes(&self) -> u64 {
        self.asset_len + self.unpublished_len + self.result_len.map_or(0, u64::from)
    }
}

/// Why a state file text is not a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StateReadError {
    /// A well-formed state file of a newer build (its `format`).
    Newer(u64),
    /// Not JSON, not an object with a known `format`, or a field is missing or wrong.
    Invalid,
}

pub(super) fn state_to_text(record: &Record) -> String {
    let mut value = serde_json::json!({
        "format": STATE_FORMAT,
        "owner": record.owner,
        "state": record.state.as_str(),
        "samples_done": record.samples_done,
        "samples_total": record.samples_total,
        "width": record.width,
        "height": record.height,
        "label": record.label,
        "created_unix": record.created_unix,
        "finished_unix": record.finished_unix,
        "result_len": record.result_len,
        "note": record.note,
    });
    if record.removing {
        value["removing"] = Value::Bool(true);
    }
    if !record.checkpoint_losses.is_empty() {
        value["checkpoint_losses"] = losses_to_value(&record.checkpoint_losses);
    }
    value.to_string()
}

/// Reads a state file's text.
///
/// # Errors
///
/// [`StateReadError::Newer`] for a `format` above [`STATE_FORMAT`], else
/// [`StateReadError::Invalid`].
pub(super) fn state_from_text(text: &str) -> Result<Record, StateReadError> {
    let value: Value = serde_json::from_str(text).map_err(|_| StateReadError::Invalid)?;
    let format = value
        .get("format")
        .and_then(Value::as_u64)
        .ok_or(StateReadError::Invalid)?;
    if format > STATE_FORMAT {
        return Err(StateReadError::Newer(format));
    }
    if format < OLDEST_STATE_FORMAT {
        return Err(StateReadError::Invalid);
    }
    record_from_value(&value).ok_or(StateReadError::Invalid)
}

fn record_from_value(value: &Value) -> Option<Record> {
    let number = |key: &str| u32::try_from(value.get(key)?.as_u64()?).ok();
    // No recorded length is not a length of zero, and a wrong value is neither.
    let result_len = match value.get("result_len") {
        None | Some(Value::Null) => None,
        Some(_) => Some(number("result_len")?),
    };
    let removing = match value.get("removing") {
        None => false,
        Some(flag) => flag.as_bool()?,
    };
    let picture = u64::from(number("width")?) * u64::from(number("height")?);
    let checkpoint_losses = match value.get("checkpoint_losses") {
        None => Vec::new(),
        Some(losses) => losses_from_value(losses, picture)?,
    };
    Some(Record {
        owner: value.get("owner")?.as_str()?.to_owned(),
        state: JobState::parse(value.get("state")?.as_str()?)?,
        samples_done: number("samples_done")?,
        samples_total: number("samples_total")?,
        width: number("width")?,
        height: number("height")?,
        label: value.get("label")?.as_str()?.to_owned(),
        created_unix: value.get("created_unix")?.as_i64()?,
        finished_unix: value.get("finished_unix").and_then(Value::as_i64),
        result_len,
        note: value
            .get("note")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        asset_len: 0,
        unpublished_len: 0,
        removing,
        leftover: false,
        checkpoint_losses,
    })
}

pub(super) fn job_file_name(id: &JobId) -> String {
    format!("{}{JOB_FILE_SUFFIX}", job_id_hex(id))
}

pub(super) fn state_file_name(id: &JobId) -> String {
    format!("{}{STATE_SUFFIX}", job_id_hex(id))
}

pub(super) fn removing_file_name(id: &JobId) -> String {
    format!("{}{REMOVING_SUFFIX}", job_id_hex(id))
}

pub(super) fn result_file_name(id: &JobId) -> String {
    format!("{}{RESULT_SUFFIX}", job_id_hex(id))
}

pub(super) fn asset_file_name(id: &JobId) -> String {
    format!("{}{ASSET_SUFFIX}", job_id_hex(id))
}

pub(super) fn checkpoint_file_name(id: &JobId) -> String {
    format!("{}{CHECKPOINT_SUFFIX}", job_id_hex(id))
}

/// The names of every file a job can own.
pub(super) fn job_file_names(id: &JobId) -> [String; 6] {
    [
        job_file_name(id),
        state_file_name(id),
        removing_file_name(id),
        result_file_name(id),
        asset_file_name(id),
        checkpoint_file_name(id),
    ]
}

/// Writes the state file of job `id`: all or nothing, so a crash leaves the old state or the
/// new one.
///
/// # Errors
///
/// [`JobError::Io`] when the file cannot be written.
pub(super) fn persist(dir: &Path, id: &JobId, record: &Record) -> Result<(), JobError> {
    write_atomic(
        &dir.join(state_file_name(id)),
        state_to_text(record).as_bytes(),
    )
    .map_err(|error| JobError::Io(format!("could not save the job state: {error}")))
}
