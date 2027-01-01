//! Start-up recovery: what [`super::JobStore::open`] makes of the files a previous run left.
//!
//! Nothing is deleted except what is surely an unfinished submission or a leftover of a write:
//!
//! - a job file or HDR map with no state file (the crash fell between the writes of one
//!   submission; the state file is the commit point) and a `*.tmp` file are removed;
//! - a state file or job file of a NEWER format refuses the store ([`recover`] fails): the
//!   server then runs without durable jobs, and nothing is lost when the owner goes back to
//!   the newer build;
//! - if a read fails before the format can be checked, recovery stops without changing the
//!   store. Malformed contents (including invalid UTF-8) move with the other files of the
//!   job to the `quarantine` folder, and the job is skipped;
//! - a `Done` job whose job file is missing or malformed keeps its picture; a job that was
//!   `Running` or `Paused` goes back to `Queued` from the samples in its checkpoint, or from
//!   sample 0 without one, and a picture it never published is removed (the state file, not
//!   the picture, says that a job ended). Recovery removes the checkpoint and map of a
//!   finished job;
//! - a `Done` job stays so only with a picture file of the recorded length. Without a picture
//!   it becomes `Failed`; with another length, no recorded length or something that is no
//!   file, it becomes `Failed` and what is there moves to the `quarantine` folder. A size
//!   that cannot be read stops recovery without changes;
//! - a job being deleted (its state file renamed to `<id>.removing.json`, or saying
//!   `removing`) is deleted further; a file that will not go stays counted to its owner. A
//!   renamed file beside a state file is a stale one and the state file wins;
//! - the checkpoint of every waiting job is read whole (the check the render makes), so a job
//!   is only reported as resumable from a sum the render will use. One that does not match the
//!   job's inputs and the render recipe is removed, and the job counts no saved samples; one in
//!   a later format or one that cannot be read is kept, and no saved samples are claimed for it.

use super::{
    DISCARDED_NOTE, LATER_FORMAT_NOTE, RESTART_NOTE, RESUME_NOTE, UNREADABLE_NOTE,
    checkpoint::{self, Found, RenderIdentity},
    cleanup::Orphan,
    disk::{Disk, Size},
    state_file::{
        ASSET_SUFFIX, CHECKPOINT_SUFFIX, REMOVING_SUFFIX, RESULT_SUFFIX, Record, STATE_FORMAT,
        STATE_SUFFIX, StateReadError, asset_file_name, checkpoint_file_name, job_file_names,
        removing_file_name, result_file_name, state_from_text,
    },
    terminal,
    types::SET_ASIDE_NOTE,
};
use pleochroma_net::messages::{JobId, job_id_hex, parse_job_id_hex};
use pleochroma_render_jobs::{
    JobFileError, JobState, from_text,
    job::{JOB_FILE_SUFFIX, JOB_FORMAT_VERSION},
};
use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::Path,
};

/// The folder (inside the job folder) that takes the files of a job that does not read.
pub(super) const QUARANTINE_DIR: &str = "quarantine";

/// The jobs recovery found.
pub(super) struct Recovered {
    pub(super) records: BTreeMap<JobId, Record>,
    /// The jobs to run, with their creation time (the caller sorts them oldest first).
    pub(super) waiting: Vec<(i64, JobId)>,
    /// Leftovers of unfinished submissions that would not go.
    pub(super) orphans: Vec<Orphan>,
}

/// The sizes of the files of a job that count against the budget.
#[derive(Debug, Clone, Copy, Default)]
struct Sizes {
    picture: Size,
    map: Size,
}

/// What can be determined without changing the directory. Keep only the digest of the job file,
/// so a store full of scenes does not have to fit in memory.
#[derive(Default)]
struct Inspected {
    state: Option<Result<Record, String>>,
    /// The state file of a job being deleted, under its renamed name.
    removing: Option<Result<Record, String>>,
    job: Option<Result<RenderIdentity, String>>,
    sizes: Sizes,
}

/// A record that stays, with the sizes of its files and what its job renders from (`None` when
/// the job file is not needed or does not read).
type Judged = (Record, Sizes, Option<RenderIdentity>);

/// The record a state file's `bytes` hold, or why they hold none.
///
/// # Errors
///
/// A file of a newer build.
fn read_state(id: &JobId, bytes: &[u8]) -> io::Result<Result<Record, String>> {
    Ok(match std::str::from_utf8(bytes) {
        Err(error) => Err(format!("its state file is not UTF-8: {error}")),
        Ok(text) => match state_from_text(text) {
            Ok(record) => Ok(record),
            Err(StateReadError::Newer(found)) => {
                return Err(newer_build(id, "state", found, STATE_FORMAT));
            }
            Err(StateReadError::Invalid) => Err("its state file is not valid".to_owned()),
        },
    })
}

impl Inspected {
    fn inspect_job(&mut self, id: &JobId, bytes: &[u8]) -> io::Result<()> {
        self.job = Some(match std::str::from_utf8(bytes) {
            Err(error) => Err(format!("its job file is not UTF-8: {error}")),
            Ok(text) => match from_text(text) {
                Ok(job) => RenderIdentity::of(&job)
                    .map_err(|error| format!("its job could not be identified: {error}")),
                Err(JobFileError::NewerFormat { found, supported }) => {
                    return Err(newer_build(id, "job", found, supported));
                }
                Err(error) => {
                    if matches!(error, JobFileError::NotAJobFile)
                        && let Some(found) = oversized_format(text)
                    {
                        return Err(newer_build(id, "job", found, JOB_FORMAT_VERSION));
                    }
                    Err(error.to_string())
                }
            },
        });
        Ok(())
    }

    /// A job without a state is an unfinished submission, handled by the sweep, unless its
    /// renamed state file says that it is being deleted.
    fn judge(self, id: &JobId) -> Option<Result<Judged, String>> {
        let Some(state) = self.state else {
            let sizes = self.sizes;
            return self.removing.map(|state| {
                state.map(|mut record| {
                    record.removing = true;
                    (record, sizes, None)
                })
            });
        };
        Some(state.and_then(|record| judge_record(id, record, self.job, self.sizes)))
    }
}

/// Whether the job of `record` is usable with its job file as `job` found it.
fn judge_record(
    id: &JobId,
    record: Record,
    job: Option<Result<RenderIdentity, String>>,
    sizes: Sizes,
) -> Result<Judged, String> {
    // The job file of a job being deleted may already be gone.
    if record.removing {
        return Ok((record, sizes, None));
    }
    let inputs = match job.unwrap_or_else(|| Err("its job file is missing".to_owned())) {
        Ok(inputs) => Some(inputs),
        Err(why) => {
            if record.state != JobState::Done {
                return Err(why);
            }
            tracing::warn!(
                "jobs: job {}: {why}; it keeps its finished picture",
                job_id_hex(id)
            );
            None
        }
    };
    Ok((record, sizes, inputs))
}

/// Recovers the store in `dir`.
///
/// # Errors
///
/// The error of listing or reading the store; [`io::ErrorKind::InvalidData`] when a state file
/// or job file was written by a newer build; the error of moving files into quarantine.
pub(super) fn recover(disk: &Disk, now: i64) -> io::Result<Recovered> {
    let dir = disk.dir();
    let mut names = Vec::new();
    let inspected = preflight(disk, &mut names)?;
    let mut records = BTreeMap::new();
    let mut waiting = Vec::new();
    let mut set_aside: HashSet<JobId> = HashSet::new();
    for (id, files) in inspected {
        let stale = files.state.is_some() && files.removing.is_some();
        if stale && disk.remove(&removing_file_name(&id)).is_err() {
            tracing::warn!(
                "jobs: job {}: a stale file of a removal stays",
                job_id_hex(&id)
            );
        }
        match files.judge(&id) {
            None => {}
            Some(Ok((mut record, sizes, inputs))) => {
                if !repair(disk, &id, &mut record, (sizes, inputs), now)? {
                    continue;
                }
                if record.state == JobState::Queued {
                    waiting.push((record.created_unix, id));
                }
                records.insert(id, record);
            }
            Some(Err(reason)) => {
                quarantine(dir, &id, &reason)?;
                set_aside.insert(id);
            }
        }
    }
    let orphans = sweep_unfinished(disk, &names, &records, &set_aside);
    Ok(Recovered {
        records,
        waiting,
        orphans,
    })
}

/// Check each recognized file independently, even if its companion is missing or malformed.
/// Defer read errors so a newer format elsewhere still supplies the reason for refusal.
fn preflight(disk: &Disk, names: &mut Vec<String>) -> io::Result<BTreeMap<JobId, Inspected>> {
    let dir = disk.dir();
    let mut inspected = BTreeMap::<JobId, Inspected>::new();
    let mut unreadable = None;
    // Keep the first reported incompatibility stable across directory enumeration orders.
    let mut entries = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_cached_key(fs::DirEntry::file_name);
    for entry in entries {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let regular = entry.file_type()?.is_file();
        if let Err(error) = measure(disk, &name, &mut inspected) {
            unreadable.get_or_insert_with(|| {
                io::Error::new(error.kind(), format!("could not check {name}: {error}"))
            });
        }
        let state = name.strip_suffix(STATE_SUFFIX);
        let removing = name.strip_suffix(REMOVING_SUFFIX);
        if let Some(id) = state
            .or(removing)
            .or_else(|| name.strip_suffix(JOB_FILE_SUFFIX))
            .and_then(parse_job_id_hex)
        {
            let bytes = if regular {
                fs::read(entry.path())
            } else {
                Err(io::Error::other("expected a regular file"))
            };
            let bytes = match bytes {
                Ok(bytes) => bytes,
                Err(error) => {
                    unreadable.get_or_insert_with(|| {
                        io::Error::new(error.kind(), format!("could not check {name}: {error}"))
                    });
                    continue;
                }
            };
            let files = inspected.entry(id).or_default();
            if state.is_some() {
                files.state = Some(read_state(&id, &bytes)?);
            } else if removing.is_some() {
                files.removing = Some(read_state(&id, &bytes)?);
            } else {
                files.inspect_job(&id, &bytes)?;
            }
        }
        if regular {
            names.push(name);
        }
    }
    if let Some(error) = unreadable {
        return Err(error);
    }
    Ok(inspected)
}

/// Notes the size of `name` when it is the picture or the map of a job.
fn measure(disk: &Disk, name: &str, inspected: &mut BTreeMap<JobId, Inspected>) -> io::Result<()> {
    let picture = name.strip_suffix(RESULT_SUFFIX);
    let Some(id) = picture
        .or_else(|| name.strip_suffix(ASSET_SUFFIX))
        .and_then(parse_job_id_hex)
    else {
        return Ok(());
    };
    let size = disk.size(name)?;
    let sizes = &mut inspected.entry(id).or_default().sizes;
    if picture.is_some() {
        sizes.picture = size;
    } else {
        sizes.map = size;
    }
    Ok(())
}

/// The job decoder's u32 probe rejects a wider integer as an unrecognized file. Protect
/// these versions too, without accepting arrays (which serde can read as structs).
fn oversized_format(text: &str) -> Option<u64> {
    #[derive(serde::Deserialize)]
    struct Probe {
        format: u64,
    }
    text.trim_start().strip_prefix('{')?;
    let probe: Probe = serde_json::from_str(text).ok()?;
    (probe.format > u64::from(u32::MAX)).then_some(probe.format)
}

fn newer_build(
    id: &JobId,
    what: &str,
    found: impl std::fmt::Display,
    supported: impl std::fmt::Display,
) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!(
            "job {} was stored by a newer build (its {what} file has format {found}; this build \
             reads up to {what} format {supported}); the job store is left untouched",
            job_id_hex(id)
        ),
    )
}

/// Puts a record that a stop interrupted back in order, and writes it when it changed.
/// `false` for a job being deleted whose files are all gone now.
fn repair(
    disk: &Disk,
    id: &JobId,
    record: &mut Record,
    (mut sizes, inputs): (Sizes, Option<RenderIdentity>),
    now: i64,
) -> io::Result<bool> {
    let map = asset_file_name(id);
    if record.removing {
        if disk.remove_job_files(id).is_ok() {
            return Ok(false);
        }
        // It comes back as nothing but a job being deleted.
        record.state = JobState::Cancelled;
        record.finished_unix.get_or_insert(now);
        record.result_len = None;
        record.unpublished_len = disk.bytes_or(&result_file_name(id), sizes.picture.bytes());
        record.asset_len = disk.bytes_or(&map, sizes.map.bytes());
        return Ok(true);
    }
    let interrupted = matches!(record.state, JobState::Running | JobState::Paused);
    if interrupted {
        record.state = JobState::Queued;
    }
    let resume_changed = record.state == JobState::Queued
        && inputs
            .is_some_and(|inputs| reconcile_checkpoint(disk, id, record, (inputs, interrupted)));
    let result_changed = reconcile_result(disk.dir(), id, record, &mut sizes.picture, now)?;
    record.asset_len = sizes.map.bytes();
    if record.state != JobState::Done {
        record.unpublished_len = sizes.picture.bytes();
    }
    // A finished job needs no map; a waiting one holds the one it was stored with.
    if terminal(record.state) {
        disk.release(id, record);
    } else if sizes.picture != Size::Absent {
        record.leftover = !disk.drop_unpublished(id, record);
    }
    if (interrupted || resume_changed || result_changed)
        && let Err(error) = disk.persist(id, record)
    {
        tracing::warn!("jobs: {error}");
    }
    Ok(true)
}

/// Makes a `Done` record agree with its picture, `found`, before it is reported. Returns
/// whether the record changed.
fn reconcile_result(
    dir: &Path,
    id: &JobId,
    record: &mut Record,
    found: &mut Size,
    now: i64,
) -> io::Result<bool> {
    if record.state != JobState::Done {
        return Ok(false);
    }
    let note = match (*found, record.result_len) {
        (Size::Absent, _) => "The finished picture is missing from the server.",
        (Size::File(bytes), Some(kept)) if bytes == u64::from(kept) => return Ok(false),
        (other, kept) => {
            tracing::warn!(
                "jobs: job {}: its picture is {other:?}, its record says {kept:?} bytes",
                job_id_hex(id)
            );
            move_aside(dir, &result_file_name(id))?;
            *found = Size::Absent;
            SET_ASIDE_NOTE
        }
    };
    record.state = JobState::Failed;
    record.result_len = None;
    note.clone_into(&mut record.note);
    record.finished_unix.get_or_insert(now);
    Ok(true)
}

/// Makes a waiting job's `samples_done` and note say what its checkpoint really holds.
/// Returns whether the record changed.
///
/// This is asked on every start, not only for a job that was rendering: the file can be
/// damaged while the job waits.
fn reconcile_checkpoint(
    disk: &Disk,
    id: &JobId,
    record: &mut Record,
    (inputs, interrupted): (RenderIdentity, bool),
) -> bool {
    let wanted = checkpoint::Resume {
        inputs,
        size: (record.width, record.height),
        samples_total: record.samples_total,
    };
    let path = disk.dir().join(checkpoint_file_name(id));
    let (done, note) = match checkpoint::inspect(&path, &wanted) {
        Ok(Found::Valid(done)) => (done, RESUME_NOTE),
        // A job that never had saved samples: nothing was lost.
        Ok(Found::Absent) if !interrupted && record.samples_done == 0 => return false,
        Ok(Found::Absent) => {
            record.checkpoint_losses.clear();
            (0, RESTART_NOTE)
        }
        Ok(Found::Invalid(why)) => {
            retire_checkpoint(disk, id, record, why);
            return true;
        }
        Ok(Found::LaterFormat) => {
            tracing::warn!(
                "jobs: the checkpoint of job {} is in a later format; it is kept and the job waits",
                job_id_hex(id)
            );
            (0, LATER_FORMAT_NOTE)
        }
        Err(error) => {
            tracing::warn!(
                "jobs: could not read the checkpoint of job {}: {error}",
                job_id_hex(id)
            );
            (0, UNREADABLE_NOTE)
        }
    };
    let changed = record.samples_done != done || record.note != note;
    record.samples_done = done;
    note.clone_into(&mut record.note);
    changed
}

/// Removes the checkpoint of job `id`, which `why` says cannot be gone on from, and takes back
/// what `record` counted for it. The record is the caller's to write.
pub(super) fn retire_checkpoint(disk: &Disk, id: &JobId, record: &mut Record, why: &str) {
    tracing::warn!(
        "jobs: the checkpoint of job {} is removed and the job renders from the start: {why}",
        job_id_hex(id)
    );
    if disk.remove(&checkpoint_file_name(id)).is_err() {
        // Checkpoints count against no budget; the next save replaces it.
        tracing::warn!("jobs: it stays until the next save");
    }
    record.samples_done = 0;
    record.checkpoint_losses.clear();
    DISCARDED_NOTE.clone_into(&mut record.note);
}

/// Moves every file of job `id` into the quarantine folder.
fn quarantine(dir: &Path, id: &JobId, reason: &str) -> io::Result<()> {
    let target = dir.join(QUARANTINE_DIR);
    fs::create_dir_all(&target)?;
    for name in job_file_names(id) {
        if dir.join(&name).is_file() {
            move_aside(dir, &name)?;
        }
    }
    tracing::warn!(
        "jobs: job {} does not read ({reason}); its files are in {}",
        job_id_hex(id),
        target.display()
    );
    Ok(())
}

/// Moves `name` into the quarantine folder, under a name that is still free there.
fn move_aside(dir: &Path, name: &str) -> io::Result<()> {
    let target = dir.join(QUARANTINE_DIR);
    fs::create_dir_all(&target)?;
    let mut to = target.join(name);
    let mut copy = 0_u32;
    while to.exists() {
        copy += 1;
        to = target.join(format!("{name}.{copy}"));
    }
    fs::rename(dir.join(name), &to)
}

/// Removes the leftovers of submissions and writes that did not finish: job files and HDR maps
/// whose state file never landed, and temporary files.
fn sweep_unfinished(
    disk: &Disk,
    names: &[String],
    records: &BTreeMap<JobId, Record>,
    set_aside: &HashSet<JobId>,
) -> Vec<Orphan> {
    let mut orphans = Vec::new();
    let known = |id: &JobId| records.contains_key(id) || set_aside.contains(id);
    for name in names {
        let owner = name
            .strip_suffix(JOB_FILE_SUFFIX)
            .or_else(|| name.strip_suffix(ASSET_SUFFIX))
            .or_else(|| name.strip_suffix(CHECKPOINT_SUFFIX))
            .and_then(parse_job_id_hex);
        let temporary = Path::new(name)
            .extension()
            .is_some_and(|extension| extension == "tmp");
        let orphan = owner.filter(|id| !known(id));
        if (temporary || orphan.is_some())
            && disk.remove(name).is_err()
            && let Some(id) = orphan
        {
            let counted = name.ends_with(ASSET_SUFFIX);
            orphans.push(Orphan {
                id,
                name: name.clone(),
                bytes: if counted { disk.bytes_or(name, 0) } else { 0 },
            });
        }
    }
    orphans
}
