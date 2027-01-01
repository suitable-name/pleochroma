//! The administrator's view of the durable job store: every owner's jobs, and cancelling or
//! deleting any of them.
//!
//! [`crate::jobs::JobStore`] answers one owner at a time (a viewer sees only its own jobs).
//! [`JobAdmin`] is the coordinator window's side: it lists every job with its owner from the
//! store's own records (one lock, no file is read) and looks an owner up through the store for
//! a cancel or a delete. The store stays the one place that changes a job; nothing here
//! writes a job file.

use crate::jobs::{CancelledBy, JobError, JobService, Limits, unix_now};
use pleochroma_net::{
    admin::status::{JobId as StatusJobId, JobState, JobStatus, JobsSummary, fingerprint_short},
    messages::{JobInfo, JobPhase},
};
use std::{collections::HashMap, path::Path, sync::Arc};

/// The job id on the wire.
type WireJobId = [u8; 16];

/// What the window says when the job is gone.
const UNKNOWN_JOB: &str = "That job no longer exists.";

/// Every owner's jobs, over one [`JobService`].
pub struct JobAdmin {
    service: Arc<JobService>,
}

impl JobAdmin {
    /// An admin view over `service`.
    #[must_use]
    pub const fn new(service: Arc<JobService>) -> Self {
        Self { service }
    }

    /// The service this view reads.
    #[must_use]
    pub const fn service(&self) -> &Arc<JobService> {
        &self.service
    }

    /// Every stored job with its owner key, newest first, read from the store's records under
    /// its one lock.
    #[must_use]
    pub fn list(&self) -> Vec<(String, JobInfo)> {
        self.service.store().list_all()
    }

    /// The job the executor renders now, see [`crate::jobs::JobStore::rendering`].
    #[must_use]
    pub fn rendering(&self) -> Option<WireJobId> {
        self.service.store().rendering()
    }

    /// Cancels a queued or running job of any owner. Returns its owner key and its state
    /// after the request (a running job is stopped by its executor a moment later).
    ///
    /// # Errors
    ///
    /// A plain sentence when the job is unknown or has already ended.
    pub fn cancel(&self, id: &WireJobId) -> Result<(String, JobInfo), String> {
        let (owner, _) = self
            .service
            .store()
            .describe(id)
            .ok_or_else(|| UNKNOWN_JOB.to_owned())?;
        let info = self
            .service
            .store()
            .cancel_by(&owner, id, CancelledBy::Administrator, unix_now())
            .map_err(plain_error)?;
        Ok((owner, info))
    }

    /// Deletes a job of any owner with its picture. Returns the job's label.
    ///
    /// # Errors
    ///
    /// A plain sentence when the job is unknown or still rendering.
    pub fn delete(&self, id: &WireJobId) -> Result<String, String> {
        let (owner, info) = self
            .service
            .store()
            .describe(id)
            .ok_or_else(|| UNKNOWN_JOB.to_owned())?;
        let label = info.label;
        self.service
            .store()
            .delete(&owner, id)
            .map_err(plain_error)?;
        Ok(label)
    }

    /// The jobs footer: retention, how many jobs are stored and how much room they use, under
    /// the limits the store runs with now (not those the settings or the environment would
    /// give a store opened afresh).
    #[must_use]
    pub fn summary(&self, jobs: &[(String, JobInfo)]) -> JobsSummary {
        let store = self.service.store();
        summarize(jobs, store.dir(), store.limits(), store.stored_bytes())
    }
}

/// A store failure in plain words (the first letter is made a capital).
fn plain_error(error: JobError) -> String {
    match error {
        JobError::Unknown => UNKNOWN_JOB.to_owned(),
        JobError::State(text) | JobError::Invalid(text) | JobError::Limit(text) => {
            capitalize(&text)
        }
        JobError::Io(text) => {
            tracing::warn!("jobs: {text}");
            "The job store could not be read or written. The log has the details.".to_owned()
        }
    }
}

/// `text` with its first character in upper case.
fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The footer numbers for `jobs` stored in `folder` under `limits`; `used` is what the store
/// counts against its byte budget (pictures and the jobs' HDR maps, the same bytes
/// `limit_bytes` limits). The jobs counted are the store's, never the files in the folder:
/// the quarantine folder (jobs that did not read at start-up, kept for the owner to look at)
/// belongs to no job and is shown nowhere in the footer.
fn summarize(jobs: &[(String, JobInfo)], folder: &Path, limits: Limits, used: u64) -> JobsSummary {
    JobsSummary {
        retention_days: u32::try_from(limits.retention_secs / 86_400).ok(),
        retention_secs: u64::try_from(limits.retention_secs).ok(),
        stored: u32::try_from(jobs.len()).unwrap_or(u32::MAX),
        max_jobs: u32::try_from(limits.max_jobs).unwrap_or(u32::MAX),
        max_active_per_owner: u32::try_from(limits.max_active_per_owner).unwrap_or(u32::MAX),
        used_bytes: used,
        limit_bytes: Some(limits.max_stored_bytes),
        folder: folder.display().to_string(),
    }
}

/// The name and the fingerprint (hex) an owner key stands for.
///
/// `certificate:<hex>` is looked up in `names` (fingerprint hex to device name) and falls back
/// to "Device" plus the short fingerprint; `address:<ip>` (a connection without TLS) is the
/// address and has no fingerprint.
#[must_use]
pub fn owner_display<S: std::hash::BuildHasher>(
    owner: &str,
    names: &HashMap<String, String, S>,
) -> (String, String) {
    if let Some(hex) = owner.strip_prefix("certificate:") {
        let name = names
            .get(hex)
            .cloned()
            .unwrap_or_else(|| format!("Device {}", fingerprint_short(hex)));
        return (name, hex.to_owned());
    }
    if let Some(address) = owner.strip_prefix("address:") {
        return (address.to_owned(), String::new());
    }
    (owner.to_owned(), String::new())
}

/// The window's state for a stored job's phase.
pub(crate) const fn state_of(phase: JobPhase) -> JobState {
    match phase {
        JobPhase::Queued => JobState::Queued,
        JobPhase::Running => JobState::Running,
        JobPhase::Done => JobState::Done,
        JobPhase::Failed => JobState::Failed,
        JobPhase::Cancelled => JobState::Cancelled,
    }
}

/// Seconds since the epoch as the status types carry them (never negative).
fn unix_u64(seconds: i64) -> u64 {
    u64::try_from(seconds).unwrap_or(0)
}

/// How far a job is, from 0.0 to 1.0 (0.0 when it asks for no samples).
fn progress_of(done: u32, total: u32) -> f32 {
    if total == 0 {
        return 0.0;
    }
    let permille = (u64::from(done) * 1000 / u64::from(total)).min(1000);
    f32::from(u16::try_from(permille).unwrap_or(1000)) / 1000.0
}

/// The jobs list the window shows. `names` maps device fingerprints (hex) to names;
/// `route` is what a running job is rendered on ("This computer").
#[must_use]
pub fn job_rows<S: std::hash::BuildHasher>(
    jobs: &[(String, JobInfo)],
    names: &HashMap<String, String, S>,
    route: &str,
) -> Vec<JobStatus> {
    jobs.iter()
        .map(|(owner, info)| {
            let (owner_name, owner_fingerprint) = owner_display(owner, names);
            JobStatus {
                id: StatusJobId(info.job_id),
                owner: owner_name,
                owner_fingerprint,
                state: state_of(info.phase),
                progress: progress_of(info.samples_done, info.samples_total),
                samples_done: info.samples_done,
                samples_total: info.samples_total,
                width: info.width,
                height: info.height,
                label: info.label.clone(),
                design_name: String::new(),
                route: if info.phase == JobPhase::Running {
                    route.to_owned()
                } else {
                    String::new()
                },
                created: unix_u64(info.created_unix),
                finished: info.finished_unix.map(unix_u64),
                result_len: info.result_len.map(u64::from),
                note: info.note.clone(),
            }
        })
        .collect()
}

/// The owner key and label of the job `rendering` ([`JobAdmin::rendering`]) among `jobs`.
#[must_use]
pub fn running_job(
    jobs: &[(String, JobInfo)],
    rendering: Option<WireJobId>,
) -> Option<(&str, &str)> {
    let rendering = rendering?;
    jobs.iter()
        .find(|(_, info)| info.job_id == rendering)
        .map(|(owner, info)| (owner.as_str(), info.label.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        jobs::JobStore,
        test_support::{TempDir, tiny_scene},
    };
    use pleochroma_net::{
        SceneState,
        messages::{JobSubmit, WireColorSpace, job_id_hex},
    };

    const NOW: i64 = 1_700_000_000;

    /// A job on the tiny scene, enlarged to the job store's 16-pixel minimum.
    fn submit(token: u8) -> JobSubmit {
        JobSubmit {
            client_token: [token; 16],
            label: format!("Job {token}"),
            scene: SceneState {
                width: 16,
                height: 16,
                ..tiny_scene()
            },
            samples: 4,
            color_space: WireColorSpace::Srgb,
        }
    }

    fn admin(label: &str) -> (JobAdmin, TempDir) {
        let dir = TempDir::new(label);
        let store = JobStore::open(dir.path(), Limits::default(), NOW).unwrap();
        (JobAdmin::new(Arc::new(JobService::new(store, None))), dir)
    }

    #[test]
    fn the_footer_counts_stored_jobs_and_budget_bytes_not_the_files_in_the_folder() {
        let (admin, dir) = admin("admin-footer");
        let store = admin.service().store();
        let info = store.submit("certificate:aa", &submit(1), NOW).unwrap();
        let claim = store
            .claim_next(
                &std::sync::atomic::AtomicBool::new(false),
                std::time::Duration::from_millis(5),
            )
            .expect("the job is queued");
        assert_eq!(claim.id, info.job_id);
        store
            .finish_done(&info.job_id, &[7_u8; 40], String::new(), NOW)
            .unwrap();
        // Stray files the store does not count: a quarantined job and a leftover map.
        let quarantine = dir.create_dir("quarantine");
        std::fs::write(quarantine.join("old.state.json"), [0_u8; 5000]).unwrap();
        std::fs::write(dir.join("stray.hdr"), [0_u8; 5000]).unwrap();

        let summary = admin.summary(&admin.list());
        assert_eq!(summary.stored, 1);
        assert_eq!(summary.used_bytes, store.stored_bytes());
        assert!(
            (40..5000).contains(&summary.used_bytes),
            "{}",
            summary.used_bytes
        );
    }

    #[test]
    fn the_list_spans_owners_newest_first_and_names_them() {
        let (admin, _dir) = admin("admin-list");
        let store = admin.service().store();
        let alice = store.submit("certificate:aa", &submit(1), NOW).unwrap();
        let bob = store
            .submit("address:10.0.0.7", &submit(2), NOW + 10)
            .unwrap();

        let jobs = admin.list();
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].1.job_id, bob.job_id, "newest first");
        assert_eq!(jobs[1].1.job_id, alice.job_id);

        let mut names = HashMap::new();
        names.insert("aa".to_owned(), "Niklas's S23".to_owned());
        let rows = job_rows(&jobs, &names, "this computer");
        assert_eq!(rows[0].owner, "10.0.0.7");
        assert_eq!(rows[0].owner_fingerprint, "");
        assert_eq!(rows[1].owner, "Niklas's S23");
        assert_eq!(rows[1].owner_fingerprint, "aa");
        assert_eq!(rows[1].state, JobState::Queued);
        assert_eq!(rows[1].label, "Job 1");
        assert!(rows[1].route.is_empty(), "a queued job has no route yet");

        let summary = admin.summary(&jobs);
        assert_eq!(summary.stored, 2);
        assert_eq!(summary.retention_days, Some(7));
        assert_eq!(summary.retention_secs, Some(7 * 24 * 3600));
        assert_eq!(summary.max_jobs, 256);
        assert_eq!(summary.max_active_per_owner, 8);
        assert_ne!(summary.folder, "");
    }

    /// The footer reports the limits the open store runs under, not those a fresh store would
    /// get from the settings or the environment (the limits in force).
    #[test]
    fn the_summary_reports_the_limits_of_the_open_store() {
        let dir = TempDir::new("admin-limits");
        let limits = Limits {
            retention_secs: 90_000,
            max_active_per_owner: 3,
            max_jobs_per_owner: 17,
            max_jobs: 17,
            max_stored_bytes_per_owner: 4096,
            max_stored_bytes: 4096,
        };
        let store = JobStore::open(dir.path(), limits, NOW).unwrap();
        let admin = JobAdmin::new(Arc::new(JobService::new(store, None)));
        let summary = admin.summary(&admin.list());
        assert_eq!(summary.retention_secs, Some(90_000));
        assert_eq!(summary.retention_days, Some(1));
        assert_eq!(summary.max_jobs, 17);
        assert_eq!(summary.max_active_per_owner, 3);
        assert_eq!(summary.limit_bytes, Some(4096));
    }

    /// The list and the owner of a cancel or delete come from the store's records: with the
    /// state file gone from the folder the job is still listed, cancelled under its owner and
    /// deleted. Fails when the view reads the job folder.
    #[test]
    fn the_list_and_the_owner_come_from_the_store_records_not_the_folder() {
        let (admin, dir) = admin("admin-from-records");
        let job = admin
            .service()
            .store()
            .submit("certificate:ff", &submit(6), NOW)
            .unwrap();
        let mut removed = 0;
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            let path = entry.unwrap().path();
            if path.to_string_lossy().ends_with(".state.json") {
                std::fs::remove_file(path).unwrap();
                removed += 1;
            }
        }
        assert_eq!(removed, 1, "the queued job has one state file");

        let listed = admin.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].0, "certificate:ff");
        let (owner, info) = admin.cancel(&job.job_id).unwrap();
        assert_eq!(owner, "certificate:ff");
        assert_eq!(info.note, "Cancelled by an administrator.");
        assert_eq!(admin.delete(&job.job_id).unwrap(), "Job 6");
    }

    #[test]
    fn an_unknown_owner_shows_the_short_fingerprint() {
        let (name, fingerprint) =
            owner_display(&format!("certificate:{}", "ab".repeat(32)), &HashMap::new());
        assert_eq!(name, "Device abababab");
        assert_eq!(fingerprint, "ab".repeat(32));
    }

    #[test]
    fn cancel_stops_a_queued_job_of_any_owner_and_a_second_cancel_says_why_not() {
        let (admin, _dir) = admin("admin-cancel");
        let queued = admin
            .service()
            .store()
            .submit("certificate:cc", &submit(3), NOW)
            .unwrap();

        let (owner, info) = admin.cancel(&queued.job_id).unwrap();
        assert_eq!(owner, "certificate:cc");
        assert_eq!(info.phase, JobPhase::Cancelled);
        let listed = admin.list();
        assert_eq!(listed[0].1.phase, JobPhase::Cancelled);

        let again = admin.cancel(&queued.job_id).unwrap_err();
        assert!(
            again.starts_with("Only a waiting or running job"),
            "{again}"
        );
        assert_eq!(admin.cancel(&[9; 16]).unwrap_err(), UNKNOWN_JOB);
    }

    #[test]
    fn delete_removes_a_job_of_any_owner_with_its_files() {
        let (admin, dir) = admin("admin-delete");
        let job = admin
            .service()
            .store()
            .submit("certificate:dd", &submit(4), NOW)
            .unwrap();
        assert_eq!(admin.list().len(), 1);

        assert_eq!(admin.delete(&job.job_id).unwrap(), "Job 4");
        assert_eq!(admin.list(), [] as [(String, JobInfo); 0]);
        assert_eq!(admin.delete(&job.job_id).unwrap_err(), UNKNOWN_JOB);
        let id = job_id_hex(&job.job_id);
        let leftovers = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(&id))
            .count();
        assert_eq!(leftovers, 0, "the job's files are gone");
    }

    #[test]
    fn a_running_job_cannot_be_deleted_but_can_be_cancelled() {
        let (admin, _dir) = admin("admin-running");
        let job = admin
            .service()
            .store()
            .submit("certificate:ee", &submit(5), NOW)
            .unwrap();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let claim = admin
            .service()
            .store()
            .claim_next(&stop, std::time::Duration::from_millis(50))
            .expect("the queued job is claimed");
        assert_eq!(claim.id, job.job_id);

        let jobs = admin.list();
        assert_eq!(
            running_job(&jobs, admin.rendering()),
            Some(("certificate:ee", "Job 5"))
        );
        let delete = admin.delete(&job.job_id).unwrap_err();
        assert!(
            delete.starts_with("A running job cannot be deleted"),
            "{delete}"
        );

        admin.cancel(&job.job_id).unwrap();
        assert!(
            claim.cancel.load(std::sync::atomic::Ordering::Acquire),
            "the running job's executor is told to stop"
        );
    }

    #[test]
    fn small_helpers_behave() {
        assert_eq!(capitalize("only a waiting job"), "Only a waiting job");
        assert_eq!(capitalize(""), "");
        assert!((progress_of(1, 4) - 0.25).abs() < f32::EPSILON);
        assert!((progress_of(9, 4) - 1.0).abs() < f32::EPSILON);
        assert!(progress_of(1, 0).abs() < f32::EPSILON);
        let info = JobInfo {
            job_id: [1; 16],
            phase: JobPhase::Done,
            samples_done: 4,
            samples_total: 4,
            width: 16,
            height: 16,
            label: "x".to_owned(),
            created_unix: 5,
            finished_unix: Some(9),
            expires_unix: None,
            result_len: Some(100),
            note: String::new(),
        };
        let rows = job_rows(&[("x".to_owned(), info)], &HashMap::new(), "here");
        assert!((rows[0].progress - 1.0).abs() < f32::EPSILON);
        assert_eq!(rows[0].finished, Some(9));
        assert_eq!(rows[0].result_len, Some(100));
    }
}
