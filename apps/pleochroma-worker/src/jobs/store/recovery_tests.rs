//! Start-up recovery: only what is surely an unfinished submission is deleted; a store
//! of a newer build is refused; a job that does not read is set aside, never removed.

use super::{
    recovery::QUARANTINE_DIR,
    state_file::{asset_file_name, job_file_name, result_file_name, state_file_name},
    *,
};
use crate::test_support::{TempDir, scene};
use pleochroma_net::messages::{WireColorSpace, job_id_hex};
use pleochroma_render_jobs::{JobFileError, from_text};

const NOW: i64 = 1_791_302_580;

fn submit(token: u8) -> JobSubmit {
    JobSubmit {
        client_token: [token; 16],
        label: format!("Job {token}"),
        scene: scene(16, 16),
        samples: 8,
        color_space: WireColorSpace::Srgb,
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

/// A store in `dir` with one queued job and one finished job; the store is closed again.
fn two_jobs(dir: &Path) -> (JobId, JobId) {
    let store = JobStore::open(dir, Limits::default(), NOW).unwrap();
    let finished = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let stop = AtomicBool::new(false);
    let claim = store.claim_next(&stop, Duration::from_millis(10)).unwrap();
    assert_eq!(claim.id, finished);
    store
        .finish_done(&claim.id, b"png", String::new(), NOW)
        .unwrap();
    let queued = store.submit("alice", &submit(2), NOW + 1).unwrap().job_id;
    (finished, queued)
}

fn rewrite_format(path: &Path, format: u64) {
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    value["format"] = serde_json::json!(format);
    fs::write(path, value.to_string()).unwrap();
}

#[test]
fn a_state_file_of_a_newer_format_refuses_the_store_and_deletes_nothing() {
    let dir = TempDir::new("recovery-newer-state");
    let (finished, queued) = two_jobs(dir.path());
    rewrite_format(&dir.join(state_file_name(&queued)), 3);
    let before = names(dir.path());

    let Err(error) = JobStore::open(dir.path(), Limits::default(), NOW + 5) else {
        panic!("a state file of a newer build must refuse the store");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("newer build"), "{error}");
    assert_eq!(names(dir.path()), before, "nothing is deleted or moved");
    assert!(dir.join(result_file_name(&finished)).is_file());
}

/// The store refused for a newer build is not only logged: the service hands back the status
/// warning line that names the folder and the reason. Fails if `open_at` returns the refusal
/// without that line (or `None` as before).
#[test]
fn a_refused_store_gives_the_status_a_warning_line_with_the_reason() {
    let dir = TempDir::new("recovery-newer-state-line");
    let (_, queued) = two_jobs(dir.path());
    rewrite_format(&dir.join(state_file_name(&queued)), 3);

    let Err(line) = crate::jobs::JobService::open_at(dir.path(), Limits::default(), None) else {
        panic!("a state file of a newer build must refuse the service");
    };
    assert!(line.starts_with("durable jobs unavailable: "), "{line}");
    assert!(line.contains("newer build"), "{line}");
    assert!(line.contains(&dir.path().display().to_string()), "{line}");
    assert!(line.contains(crate::jobs::JOB_DIR_ENV), "{line}");
}

#[test]
fn a_job_file_of_a_newer_format_refuses_the_store_and_deletes_nothing() {
    let dir = TempDir::new("recovery-newer-job");
    let (finished, queued) = two_jobs(dir.path());
    rewrite_format(&dir.join(job_file_name(&queued)), 9999);
    let before = names(dir.path());

    let Err(error) = JobStore::open(dir.path(), Limits::default(), NOW + 5) else {
        panic!("a job file of a newer build must refuse the store");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(names(dir.path()), before);
    assert!(dir.join(result_file_name(&finished)).is_file());
}

#[test]
fn an_unreadable_state_file_moves_its_job_to_the_quarantine_folder() {
    let dir = TempDir::new("recovery-unreadable-state");
    let (finished, queued) = two_jobs(dir.path());
    // Not valid UTF-8: the read fails, as a read error would.
    fs::write(dir.join(state_file_name(&finished)), [0xFF, 0xFE, 0x00]).unwrap();

    let store = JobStore::open(dir.path(), Limits::default(), NOW + 5).unwrap();
    assert_eq!(store.status("alice", &finished), Err(JobError::Unknown));
    assert!(
        store.status("alice", &queued).is_ok(),
        "the other job stays"
    );
    let held = names(&dir.join(QUARANTINE_DIR));
    for name in [
        state_file_name(&finished),
        job_file_name(&finished),
        result_file_name(&finished),
    ] {
        assert!(
            held.contains(&name),
            "{name} is kept in quarantine: {held:?}"
        );
    }
    assert_eq!(
        fs::read(dir.join(QUARANTINE_DIR).join(result_file_name(&finished))).unwrap(),
        b"png",
        "the finished picture is kept intact"
    );
    assert!(!dir.join(result_file_name(&finished)).exists());
}

#[test]
fn a_state_file_that_is_not_valid_is_set_aside_not_deleted() {
    let dir = TempDir::new("recovery-invalid-state");
    let (_, queued) = two_jobs(dir.path());
    fs::write(dir.join(state_file_name(&queued)), "not json").unwrap();

    let store = JobStore::open(dir.path(), Limits::default(), NOW + 5).unwrap();
    assert_eq!(store.status("alice", &queued), Err(JobError::Unknown));
    let held = names(&dir.join(QUARANTINE_DIR));
    assert!(held.contains(&state_file_name(&queued)), "{held:?}");
    assert!(held.contains(&job_file_name(&queued)), "{held:?}");
}

#[test]
fn a_done_job_keeps_its_picture_when_its_job_file_no_longer_validates() {
    let dir = TempDir::new("recovery-done-keeps-picture");
    let (finished, _) = two_jobs(dir.path());
    // A later build tightened the validation: the job file no longer reads.
    fs::write(dir.join(job_file_name(&finished)), "{}").unwrap();

    let store = JobStore::open(dir.path(), Limits::default(), NOW + 5).unwrap();
    let info = store.status("alice", &finished).unwrap();
    assert_eq!(info.phase, JobPhase::Done);
    assert_eq!(store.result("alice", &finished).unwrap().1, b"png");
    assert!(
        !dir.join(QUARANTINE_DIR).exists(),
        "a finished job is not set aside"
    );
}

#[test]
fn an_unfinished_job_whose_job_file_does_not_validate_is_set_aside() {
    let dir = TempDir::new("recovery-unfinished-bad-job");
    let (_, queued) = two_jobs(dir.path());
    fs::write(dir.join(job_file_name(&queued)), "{}").unwrap();

    let store = JobStore::open(dir.path(), Limits::default(), NOW + 5).unwrap();
    assert_eq!(store.status("alice", &queued), Err(JobError::Unknown));
    let held = names(&dir.join(QUARANTINE_DIR));
    assert!(held.contains(&job_file_name(&queued)), "{held:?}");
    assert!(held.contains(&state_file_name(&queued)), "{held:?}");
}

#[test]
fn only_an_unfinished_submission_and_temporary_files_are_removed() {
    let dir = TempDir::new("recovery-sweep");
    let (finished, queued) = two_jobs(dir.path());
    let stray = [0xAB_u8; 16];
    // A crash between the writes of one submission: the map and the job file, no state file.
    fs::write(dir.join(job_file_name(&stray)), "{}").unwrap();
    fs::write(dir.join(asset_file_name(&stray)), "map").unwrap();
    fs::write(dir.join("leftover.png.tmp"), "x").unwrap();
    // A job of this owner that does read, and a foreign file, stay.
    fs::write(dir.join("notes.txt"), "mine").unwrap();

    let store = JobStore::open(dir.path(), Limits::default(), NOW + 5).unwrap();
    let left = names(dir.path());
    assert!(
        !left
            .iter()
            .any(|name| name.starts_with(&job_id_hex(&stray))),
        "{left:?}"
    );
    assert!(!left.contains(&"leftover.png.tmp".to_owned()), "{left:?}");
    assert!(left.contains(&"notes.txt".to_owned()), "{left:?}");
    assert!(store.status("alice", &finished).is_ok());
    assert!(store.status("alice", &queued).is_ok());
}

#[test]
fn a_waiting_job_keeps_its_map_and_a_finished_one_drops_it_at_start_up() {
    let dir = TempDir::new("recovery-assets");
    let (finished, queued) = two_jobs(dir.path());
    fs::write(dir.join(asset_file_name(&queued)), vec![7_u8; 100]).unwrap();
    fs::write(dir.join(asset_file_name(&finished)), vec![7_u8; 100]).unwrap();

    let store = JobStore::open(dir.path(), Limits::default(), NOW + 5).unwrap();
    assert_eq!(store.load_asset(&queued), Some(vec![7_u8; 100]));
    assert_eq!(store.load_asset(&finished), None);
    assert!(!dir.join(asset_file_name(&finished)).exists());
}

/// A directory has no byte value. Include empty directories and files below the store root.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut tree = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = PathBuf::from(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            for (relative, bytes) in snapshot(&entry.path()) {
                tree.insert(name.join(relative), bytes);
            }
            tree.insert(name, None);
        } else {
            tree.insert(name, Some(fs::read(entry.path()).unwrap()));
        }
    }
    tree
}

fn assert_refusal(dir: &Path, id: &JobId, kind: &str, version: u64) {
    let before = snapshot(dir);
    let Err(error) = JobStore::open(dir, Limits::default(), NOW + 5) else {
        panic!("opened a store containing a newer {kind} file");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    let reason = format!(
        "job {} was stored by a newer build (its {kind} file has format {version};",
        job_id_hex(id)
    );
    let message = error.to_string();
    assert!(message.starts_with(&reason), "{message}");
    assert!(
        message.ends_with("the job store is left untouched"),
        "{message}"
    );
    assert!(!dir.join(QUARANTINE_DIR).exists());
    assert_eq!(snapshot(dir), before, "store startup changed the fixture");

    let Err(line) = crate::jobs::JobService::open_at(dir, Limits::default(), None) else {
        panic!("service ignored a newer {kind} file");
    };
    assert!(line.starts_with("durable jobs unavailable: "), "{line}");
    assert!(line.contains(&dir.display().to_string()), "{line}");
    assert!(line.contains(&message), "{line}");
    assert!(line.contains(crate::jobs::JOB_DIR_ENV), "{line}");
    assert!(!dir.join(QUARANTINE_DIR).exists());
    assert_eq!(snapshot(dir), before, "service startup changed the fixture");
}

fn make_newer_job(dir: &Path, id: &JobId) {
    let file = dir.join(job_file_name(id));
    from_text(&fs::read_to_string(&file).unwrap()).unwrap();
    rewrite_format(&file, 9999);
    assert!(matches!(
        from_text(&fs::read_to_string(&file).unwrap()),
        Err(JobFileError::NewerFormat { found: 9999, .. })
    ));
}

/// Leave a complete set of five files on a job with invalid state. The queued job is healthy.
fn bad_state(dir: &Path) -> (JobId, JobId) {
    let (finished, queued) = two_jobs(dir);
    fs::write(dir.join(state_file_name(&finished)), [0xFF, 0xFE, 0]).unwrap();
    fs::write(dir.join(asset_file_name(&finished)), b"map").unwrap();
    fs::write(dir.join(checkpoint_file_name(&finished)), b"checkpoint").unwrap();
    fs::create_dir(dir.join("notes")).unwrap();
    fs::write(dir.join("notes/keep.tmp"), b"mine").unwrap();
    (finished, queued)
}

#[test]
fn a_newer_job_with_invalid_utf8_state_refuses_the_whole_store() {
    let dir = TempDir::new("recovery-newer-with-bad-state");
    let (finished, _) = bad_state(dir.path());
    make_newer_job(dir.path(), &finished);
    assert_refusal(dir.path(), &finished, "job", 9999);
}

#[test]
fn only_the_malformed_current_record_moves_to_quarantine_intact() {
    let dir = TempDir::new("recovery-current-with-bad-state");
    let (finished, queued) = bad_state(dir.path());
    let mut expected = snapshot(dir.path());
    expected.insert(PathBuf::from(QUARANTINE_DIR), None);
    for suffix in [".state.json", ".job.json", ".png", ".hdr", ".acc"] {
        let name = format!("{}{suffix}", job_id_hex(&finished));
        let bytes = expected.remove(Path::new(&name)).unwrap().unwrap();
        expected.insert(Path::new(QUARANTINE_DIR).join(name), Some(bytes));
    }

    let store = JobStore::open(dir.path(), Limits::default(), NOW + 5).unwrap();
    assert_eq!(store.status("alice", &finished), Err(JobError::Unknown));
    assert_eq!(
        store.status("alice", &queued).unwrap().phase,
        JobPhase::Queued
    );
    assert_eq!(snapshot(dir.path()), expected);
}

/// The running job would have its state rewritten. The second job would be quarantined.
/// Both sort before the third job, regardless of the listing order or the token hashes.
fn before_later_record(dir: &Path) -> JobId {
    let store = JobStore::open(dir, Limits::default(), NOW).unwrap();
    let mut jobs = [submit(1), submit(2), submit(3)];
    jobs.sort_by_key(|job| derive_job_id("alice", &job.client_token));
    let [first, second, last] = jobs.map(|job| store.submit("alice", &job, NOW).unwrap().job_id);
    assert!(first < second && second < last);
    let stop = AtomicBool::new(false);
    let claim = store.claim_next(&stop, Duration::from_millis(10)).unwrap();
    assert_eq!(claim.id, first);
    drop(store);
    let job = from_text(&fs::read_to_string(dir.join(job_file_name(&first))).unwrap()).unwrap();
    checkpoint::save(
        &dir.join(checkpoint_file_name(&first)),
        &RenderIdentity::of(&job).unwrap(),
        (16, 16),
        2,
        &[glam::Vec3::ONE; 256],
    )
    .unwrap();
    fs::write(dir.join(state_file_name(&second)), b"{").unwrap();
    fs::write(dir.join(result_file_name(&second)), b"png").unwrap();
    fs::write(dir.join("write.tmp"), b"unfinished").unwrap();
    last
}

#[test]
fn a_later_newer_state_prevents_earlier_repair_and_quarantine() {
    let dir = TempDir::new("recovery-later-newer-state");
    let last = before_later_record(dir.path());
    rewrite_format(&dir.join(state_file_name(&last)), 9999);
    fs::write(dir.join(job_file_name(&last)), [0xFF]).unwrap();
    assert_refusal(dir.path(), &last, "state", 9999);
}

#[test]
fn a_later_newer_job_prevents_earlier_repair_and_quarantine() {
    let dir = TempDir::new("recovery-later-newer-job");
    let last = before_later_record(dir.path());
    make_newer_job(dir.path(), &last);
    assert_refusal(dir.path(), &last, "job", 9999);
}

#[test]
fn a_nonnumeric_format_allows_earlier_repair_and_quarantines_the_bad_job() {
    let dir = TempDir::new("recovery-malformed-job-format");
    let last = before_later_record(dir.path());
    let file = job_file_name(&last);
    let malformed = br#"{"format":"9999"}"#;
    fs::write(dir.join(&file), malformed).unwrap();

    let store = JobStore::open(dir.path(), Limits::default(), NOW + 5).unwrap();
    let remaining = store.list("alice");
    assert_eq!(remaining.len(), 1);
    let resumed = &remaining[0];
    assert_eq!(resumed.phase, JobPhase::Queued);
    assert_eq!(resumed.samples_done, 2);
    assert_eq!(resumed.note, RESUME_NOTE);
    assert!(dir.join(checkpoint_file_name(&resumed.job_id)).is_file());
    assert_eq!(store.status("alice", &last), Err(JobError::Unknown));
    assert_eq!(
        fs::read(dir.join(QUARANTINE_DIR).join(file)).unwrap(),
        malformed
    );
    assert!(!dir.join("write.tmp").exists());
}

#[test]
fn a_blocked_job_path_prevents_cleanup_without_hiding_a_newer_state() {
    let dir = TempDir::new("recovery-blocked-path");
    let last = before_later_record(dir.path());
    let job = dir.join(job_file_name(&last));
    fs::remove_file(&job).unwrap();
    fs::create_dir(&job).unwrap();
    let before = snapshot(dir.path());
    let Err(error) = JobStore::open(dir.path(), Limits::default(), NOW + 5) else {
        panic!("a job path could not be checked");
    };
    assert!(error.to_string().contains(&job_file_name(&last)), "{error}");
    assert_eq!(snapshot(dir.path()), before);

    rewrite_format(&dir.join(state_file_name(&last)), 9999);
    assert_refusal(dir.path(), &last, "state", 9999);
}

/// One finished job, one queued job, and an interrupted submission of a valid current job.
fn with_unfinished_submission(dir: &Path) -> (JobId, JobId, JobId) {
    let (finished, queued) = two_jobs(dir);
    let store = JobStore::open(dir, Limits::default(), NOW + 2).unwrap();
    let stray = store.submit("alice", &submit(3), NOW + 2).unwrap().job_id;
    drop(store);
    fs::remove_file(dir.join(state_file_name(&stray))).unwrap();
    fs::write(dir.join(asset_file_name(&stray)), b"current map").unwrap();
    fs::write(dir.join("write.tmp"), b"partial write").unwrap();
    from_text(&fs::read_to_string(dir.join(job_file_name(&stray))).unwrap()).unwrap();
    (finished, queued, stray)
}

#[test]
fn a_newer_job_without_state_prevents_the_entire_sweep() {
    let dir = TempDir::new("recovery-newer-orphan");
    let (_, queued, _) = with_unfinished_submission(dir.path());
    fs::remove_file(dir.join(state_file_name(&queued))).unwrap();
    make_newer_job(dir.path(), &queued);
    fs::write(dir.join(asset_file_name(&queued)), b"newer map").unwrap();
    assert_refusal(dir.path(), &queued, "job", 9999);
}

#[test]
fn a_job_version_wider_than_u32_is_preserved_without_state() {
    let dir = TempDir::new("recovery-wide-format");
    let (_, _, stray) = with_unfinished_submission(dir.path());
    let version = u64::from(u32::MAX) + 1;
    rewrite_format(&dir.join(job_file_name(&stray)), version);
    assert_refusal(dir.path(), &stray, "job", version);
}

#[test]
fn a_supported_unfinished_submission_is_swept_and_healthy_jobs_remain() {
    let dir = TempDir::new("recovery-current-orphan");
    let (finished, queued, stray) = with_unfinished_submission(dir.path());
    let mut expected = snapshot(dir.path());
    for name in [
        job_file_name(&stray),
        asset_file_name(&stray),
        "write.tmp".to_owned(),
    ] {
        assert!(expected.remove(Path::new(&name)).is_some());
    }
    let store = JobStore::open(dir.path(), Limits::default(), NOW + 5).unwrap();
    assert_eq!(store.status("alice", &stray), Err(JobError::Unknown));
    assert_eq!(
        store.status("alice", &queued).unwrap().phase,
        JobPhase::Queued
    );
    assert_eq!(store.result("alice", &finished).unwrap().1, b"png");
    assert_eq!(snapshot(dir.path()), expected);
}
