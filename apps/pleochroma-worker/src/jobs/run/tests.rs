//! The executor loop with an injected renderer and an injected lane state: what happens to a
//! job when its render ends in each way, the observer, and the render lane gate.

use super::*;
use crate::{
    jobs::Limits,
    test_support::{TempDir, hdr_scene, scene, unique_hdr},
};
use pleochroma_net::messages::{JobSubmit, MAX_JOB_RESULT_LEN, WireColorSpace};
use std::{cell::Cell, sync::Mutex};

const NOW: i64 = 1_791_302_580;

fn open(name: &str) -> (JobStore, TempDir) {
    let dir = TempDir::new(name);
    let store = JobStore::open(dir.path(), Limits::default(), unix_now()).unwrap();
    (store, dir)
}

fn submit(store: &JobStore, owner: &str, token: u8) -> JobId {
    let request = JobSubmit {
        client_token: [token; 16],
        label: format!("Job {token}"),
        scene: scene(16, 16),
        samples: 8,
        color_space: WireColorSpace::Srgb,
    };
    store.submit(owner, &request, NOW).unwrap().job_id
}

fn phase(store: &JobStore, owner: &str, id: &JobId) -> JobPhase {
    store.status(owner, id).unwrap().phase
}

fn silent(_: &JobId) {}

#[test]
fn a_stop_puts_the_running_job_back_in_the_queue_with_its_progress() {
    let (store, _dir) = open("run-stop");
    let id = submit(&store, "alice", 1);
    let stop = AtomicBool::new(false);
    run_with(&store, &stop, &silent, &|| true, &|_, _, _| {
        stop.store(true, Ordering::Release);
        Outcome::Interrupted(Interruption::Saved { saved: 3 })
    });
    let info = store.status("alice", &id).unwrap();
    assert_eq!(info.phase, JobPhase::Queued);
    assert_eq!(info.samples_done, 3);
}

#[test]
fn a_panicking_render_fails_that_job_and_the_executor_goes_on() {
    let (store, _dir) = open("run-panic");
    let first = submit(&store, "alice", 1);
    let second = submit(&store, "bob", 2);
    let stop = AtomicBool::new(false);
    let rendered = Cell::new(0_u32);
    run_with(&store, &stop, &silent, &|| true, &|_, _, _| {
        rendered.set(rendered.get() + 1);
        assert!(rendered.get() > 1, "the first render panics");
        stop.store(true, Ordering::Release);
        Outcome::Done(vec![1, 2, 3], String::new())
    });
    let phases = [
        phase(&store, "alice", &first),
        phase(&store, "bob", &second),
    ];
    assert!(phases.contains(&JobPhase::Failed), "{phases:?}");
    assert!(phases.contains(&JobPhase::Done), "{phases:?}");
    let failed = if phases[0] == JobPhase::Failed {
        store.status("alice", &first).unwrap()
    } else {
        store.status("bob", &second).unwrap()
    };
    assert_eq!(failed.note, PANIC_NOTE);
}

/// A panic of a render fails that job alone, with a plain sentence, and is
/// logged with its id. Fails when the panic is swallowed without a line or ends more jobs.
#[test]
fn a_panicking_render_is_logged_with_the_jobs_id() {
    let (store, _dir) = open("run-panic-log");
    let id = submit(&store, "alice", 1);
    let waiting = submit(&store, "alice", 2);
    let stop = AtomicBool::new(false);
    let ((), log) = crate::assets::location_tests::log_of(|| {
        run_with(&store, &stop, &silent, &|| true, &|_, _, _| {
            stop.store(true, Ordering::Release);
            panic!("the render panics");
        });
    });
    let line = format!("rendering job {} panicked", job_id_hex(&id));
    assert!(log.contains(&line), "{log:?}");
    let failed = store.status("alice", &id).unwrap();
    assert_eq!(
        (failed.phase, failed.note.as_str()),
        (JobPhase::Failed, PANIC_NOTE)
    );
    assert_eq!(phase(&store, "alice", &waiting), JobPhase::Queued);
}

/// A job stored under the Grading tray with a tray option is rendered without it, and the
/// finished job's note says so after what the picture itself says. Fails when the owner is
/// given the picture without a word.
#[test]
fn a_finished_grading_tray_job_says_which_tray_option_was_switched_off() {
    let (store, dir) = open("run-tray-note");
    let id = submit(&store, "alice", 1);
    let path = dir.join(format!("{}.job.json", job_id_hex(&id)));
    let mut job: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    job["scene"]["lighting_preset"] =
        serde_json::to_value(pleochroma::optics::raytracer::LightingPreset::IsoHemisphere).unwrap();
    job["scene"]["backdrop"] = serde_json::json!(0.9);
    job["scene"]["stone_shadow"] = serde_json::json!(true);
    job["format"] = serde_json::json!(3);
    std::fs::write(&path, job.to_string()).unwrap();
    let stop = AtomicBool::new(false);
    run_with(&store, &stop, &silent, &|| true, &|_, job, _| {
        assert!(!job.scene.stone_shadow);
        stop.store(true, Ordering::Release);
        Outcome::Done(vec![1], "Picture note.".to_owned())
    });
    let info = store.status("alice", &id).unwrap();
    assert_eq!(
        (info.phase, info.note.as_str()),
        (
            JobPhase::Done,
            "Picture note. Stone Shadow was switched off: the Grading tray does not take it."
        )
    );
}

/// An observer that panics (on the start and on the end of every job) neither
/// stops the executor nor costs a job its result: both jobs are rendered and end `Done`.
#[test]
fn a_panic_of_the_observer_does_not_stop_the_executor_or_lose_the_result() {
    let (store, _dir) = open("run-observer-panic");
    let first = submit(&store, "alice", 1);
    let second = submit(&store, "bob", 2);
    let stop = AtomicBool::new(false);
    let rendered = Cell::new(0_u32);
    let heard = Cell::new(0_u32);
    run_with(
        &store,
        &stop,
        &|_| {
            heard.set(heard.get() + 1);
            panic!("the observer is broken");
        },
        &|| true,
        &|_, _, _| {
            rendered.set(rendered.get() + 1);
            if rendered.get() == 2 {
                stop.store(true, Ordering::Release);
            }
            Outcome::Done(vec![7], String::new())
        },
    );
    assert_eq!(rendered.get(), 2, "the second job was still taken");
    assert_eq!(
        heard.get(),
        4,
        "each job told the observer twice, panic or not"
    );
    assert_eq!(phase(&store, "alice", &first), JobPhase::Done);
    assert_eq!(phase(&store, "bob", &second), JobPhase::Done);
}

#[test]
fn a_job_whose_file_is_gone_fails_with_a_sentence_and_is_not_rendered() {
    let (store, dir) = open("run-missing-file");
    let id = submit(&store, "alice", 1);
    for entry in std::fs::read_dir(dir.path()).unwrap().flatten() {
        if entry.file_name().to_string_lossy().ends_with(".job.json") {
            std::fs::remove_file(entry.path()).unwrap();
        }
    }
    let stop = AtomicBool::new(false);
    let rendered = Cell::new(false);
    run_with(
        &store,
        &stop,
        &|_| stop.store(true, Ordering::Release),
        &|| true,
        &|_, _, _| {
            rendered.set(true);
            Outcome::Cancelled
        },
    );
    assert!(!rendered.get());
    let info = store.status("alice", &id).unwrap();
    assert_eq!(info.phase, JobPhase::Failed);
    assert!(info.note.contains("job file"), "{}", info.note);
}

#[test]
fn the_observer_hears_of_a_job_when_it_starts_and_when_it_ends() {
    let (store, _dir) = open("run-observer");
    let id = submit(&store, "alice", 1);
    let stop = AtomicBool::new(false);
    let heard = Mutex::new(Vec::new());
    run_with(
        &store,
        &stop,
        &|heard_id| {
            heard.lock().unwrap().push(*heard_id);
            if heard.lock().unwrap().len() == 2 {
                stop.store(true, Ordering::Release);
            }
        },
        &|| true,
        &|_, _, _| Outcome::Done(vec![9], String::new()),
    );
    assert_eq!(*heard.lock().unwrap(), vec![id, id]);
    assert_eq!(phase(&store, "alice", &id), JobPhase::Done);
}

/// A lane that is on when the executor claims and off an instant later: the job goes back in
/// the queue and is not rendered.
#[test]
fn a_job_claimed_just_before_the_lane_went_off_is_requeued_not_rendered() {
    let (store, _dir) = open("run-lane-race");
    let id = submit(&store, "alice", 1);
    let stop = AtomicBool::new(false);
    let asked = Cell::new(0_u32);
    let rendered = Cell::new(false);
    run_with(
        &store,
        &stop,
        &|_| stop.store(true, Ordering::Release),
        &|| {
            asked.set(asked.get() + 1);
            // The claim under the store lock sees the lane on; every later look sees it off.
            asked.get() == 1
        },
        &|_, _, _| {
            rendered.set(true);
            Outcome::Done(vec![1], String::new())
        },
    );
    assert!(!rendered.get());
    assert_eq!(phase(&store, "alice", &id), JobPhase::Queued);
}

/// A picture over the result limit fails the job with a sentence for the
/// job list, never the `Debug` form of the error, and nothing is kept. Fails when the note is
/// built with `{error:?}` again or the length is not checked.
#[test]
fn a_picture_over_the_result_limit_fails_the_job_with_a_sentence() {
    let (store, dir) = open("run-too-big");
    let id = submit(&store, "alice", 1);
    let stop = AtomicBool::new(false);
    let too_big = usize::try_from(MAX_JOB_RESULT_LEN).unwrap() + 1;
    run_with(
        &store,
        &stop,
        &|_| stop.store(true, Ordering::Release),
        &|| true,
        &|_, _, _| Outcome::Done(vec![0; too_big], String::new()),
    );
    let info = store.status("alice", &id).unwrap();
    assert_eq!(info.phase, JobPhase::Failed);
    assert!(info.note.contains("result limit"), "{}", info.note);
    assert!(!info.note.contains("Limit("), "{}", info.note);
    let png = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().ends_with(".png"));
    assert!(!png, "no picture is written");
}

/// A job whose scene is lit by the map of `bytes`, stored with `held` as its own copy of the
/// map; returns the job's id and its file.
fn hdr_job(store: &JobStore, dir: &TempDir, bytes: &[u8], held: &[u8]) -> (JobId, RenderJobFile) {
    let request = JobSubmit {
        client_token: [7; 16],
        label: "Lit by a map".to_owned(),
        scene: hdr_scene(bytes, (8, 4), (16, 16)),
        samples: 2,
        color_space: WireColorSpace::Srgb,
    };
    let copy = dir.create_dir("source").join("map.hdr");
    std::fs::write(&copy, held).unwrap();
    let id = store
        .submit_with_asset("alice", &request, Some(&copy), NOW)
        .unwrap()
        .job_id;
    let (job, _) = store.load_job(&id).unwrap();
    (id, job)
}

/// The job's own copy of its map is used when it is the bytes the scene names.
/// Fails when the job's copy is not looked at (the cache is `None` here).
#[test]
fn a_job_is_lit_by_the_map_it_owns_when_the_cache_is_gone() {
    let (store, dir) = open("run-own-map");
    let map = unique_hdr(8, 4);
    let (id, job) = hdr_job(&store, &dir, &map, &map);
    let pinned = pin_hdr(&store, None, &id, &job).unwrap().expect("a map");
    assert_eq!((pinned.width(), pinned.height()), (8, 4));
}

/// A copy whose bytes are not the hash the scene names is a damaged copy: the job
/// fails with a sentence and the map is not looked for anywhere else. Fails when the check of the
/// copy's hash is dropped (the damaged bytes would be decoded) or when "missing" and "damaged"
/// are told apart no more.
#[test]
fn a_damaged_copy_of_a_jobs_map_fails_the_job_with_a_sentence() {
    let (store, dir) = open("run-damaged-map");
    let map = unique_hdr(8, 4);
    let other = unique_hdr(8, 4);
    let (id, job) = hdr_job(&store, &dir, &map, &other);
    let Err(note) = pin_hdr(&store, None, &id, &job) else {
        panic!("a damaged copy is refused");
    };
    assert!(note.contains("damaged"), "{note}");
}

/// A job with no copy of its map and no cache to find it in fails with the sentence
/// that says to submit again, never a studio-lit picture.
#[test]
fn a_job_whose_map_is_nowhere_fails_with_a_sentence() {
    let (store, _dir) = open("run-no-map");
    let id = submit(&store, "alice", 1);
    let (mut job, _) = store.load_job(&id).unwrap();
    job.scene = hdr_scene(&unique_hdr(8, 4), (8, 4), (16, 16));
    let Err(note) = pin_hdr(&store, None, &id, &job) else {
        panic!("a map that is nowhere is refused");
    };
    assert!(note.contains("no longer on the server"), "{note}");
}

/// While the lane is off nothing is claimed; once it is on the same job is.
#[test]
fn no_job_is_claimed_while_the_lane_is_off() {
    let (store, _dir) = open("run-lane-off");
    let id = submit(&store, "alice", 1);
    let stop = AtomicBool::new(false);
    assert!(
        store
            .claim_next_while(&stop, Duration::from_millis(1), &|| false)
            .is_none()
    );
    assert_eq!(phase(&store, "alice", &id), JobPhase::Queued);
    let claim = store
        .claim_next_while(&stop, Duration::from_millis(1), &|| true)
        .expect("the lane is on");
    assert_eq!(claim.id, id);
}
