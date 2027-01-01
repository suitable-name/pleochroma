//! Tests of the durable job store: idempotent submission, owner isolation, the limits, the
//! queue, cancellation, results and retention. No renderer is involved. Start-up recovery is
//! tested in `store/recovery_tests.rs`, the per-owner quotas and the turn order in
//! `store/quota_tests.rs`.

use super::{
    losses::CheckpointLoss,
    state_file::{
        Record, StateReadError, job_file_name, state_file_name, state_from_text, state_to_text,
    },
    *,
};
use crate::test_support::{TempDir, scene};
use pleochroma::optics::raytracer::{Camera, LightingPreset};
use pleochroma_net::{
    messages::{MAX_JOB_SAMPLES, WireColorSpace, hash_hex, job_id_hex},
    scene::{HdrEnvironment, SceneEnvironment, SceneState},
};
use pleochroma_render_jobs::{JobColorSpace, JobKind, StillJob, codec::ReadNotes};
use serde_json::Value;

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

fn open(name: &str, limits: Limits) -> (JobStore, TempDir) {
    let dir = TempDir::new(name);
    let store = JobStore::open(dir.path(), limits, NOW).unwrap();
    (store, dir)
}

#[test]
fn submitting_the_same_token_twice_returns_the_same_job() {
    let (store, _dir) = open("idempotent", Limits::default());
    let first = store.submit("alice", &submit(1), NOW).unwrap();
    let again = store.submit("alice", &submit(1), NOW + 5).unwrap();
    assert_eq!(first, again);
    assert_eq!(first.phase, JobPhase::Queued);
    assert_eq!(
        (first.samples_total, first.width, first.height),
        (8, 16, 16)
    );
    assert_eq!(store.list("alice").len(), 1);
    // A different token is a different job.
    let other = store.submit("alice", &submit(2), NOW).unwrap();
    assert_ne!(other.job_id, first.job_id);
}

#[test]
fn a_stored_job_is_the_desktop_render_queue_job_file() {
    let (store, _dir) = open("jobfile", Limits::default());
    let info = store.submit("alice", &submit(3), NOW).unwrap();
    let (job, _) = store.load_job(&info.job_id).unwrap();
    assert_eq!(job.token, job_id_hex(&info.job_id));
    assert_eq!(job.label, "Job 3");
    assert!(matches!(
        job.kind,
        JobKind::Still(StillJob {
            samples_per_pixel: 8,
            color_space: JobColorSpace::Srgb,
            ..
        })
    ));
    assert_eq!(job.scene, scene(16, 16));
    assert!(job.hdr.is_none());
    assert_eq!(job.output, format!("{}.png", job_id_hex(&info.job_id)));
}

#[test]
fn an_hdr_scene_names_its_map_in_the_job_file() {
    let (store, _dir) = open("hdr", Limits::default());
    let mut request = submit(4);
    request.scene.environment = SceneEnvironment::Hdr(HdrEnvironment {
        content_hash: [0xAB; 32],
        width: 64,
        height: 32,
    });
    let info = store.submit("alice", &request, NOW).unwrap();
    let (job, _) = store.load_job(&info.job_id).unwrap();
    let source = job.hdr.expect("the map is named");
    assert_eq!(source.sha256_hex, hash_hex(&[0xAB; 32]));
}

/// A desktop sends the Ray options of its export dialog (16 taps) inside a Path-Traced scene.
/// They mean nothing there, and the job file cannot carry them (it leaves the `engine` key out
/// for a Path-Traced job), so a submission checked that way would be refused as a job that does not read
/// back. The stored job carries the one canonical value in both copies.
#[test]
fn a_path_traced_scene_with_dialog_ray_options_is_stored() {
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
    let (store, _dir) = open("ray-options", Limits::default());
    let mut request = submit(6);
    request.scene.engine = EngineSpec {
        engine: RenderEngine::PathTraced,
        ray: RayOptions {
            aa_taps: 16,
            fire: true,
        },
    };
    let info = store
        .submit("alice", &request, NOW)
        .expect("the job is stored");
    let (job, _) = store.load_job(&info.job_id).expect("the job reads back");
    assert_eq!(job.engine, job.scene.engine);
    assert_eq!(job.engine.ray, RayOptions::default());
    assert_eq!(job.engine.engine, RenderEngine::PathTraced);
}

#[test]
fn owners_cannot_see_or_touch_each_others_jobs() {
    let (store, _dir) = open("owners", Limits::default());
    let mine = store.submit("alice", &submit(5), NOW).unwrap();
    // Bob sending Alice's id learns nothing: the job is simply unknown to him.
    assert_eq!(store.status("bob", &mine.job_id), Err(JobError::Unknown));
    assert_eq!(
        store.cancel("bob", &mine.job_id, NOW),
        Err(JobError::Unknown)
    );
    assert_eq!(store.delete("bob", &mine.job_id), Err(JobError::Unknown));
    assert_eq!(store.result("bob", &mine.job_id), Err(JobError::Unknown));
    assert_eq!(store.list("bob"), []);
    // The same token from Bob is Bob's own job, with another id.
    let theirs = store.submit("bob", &submit(5), NOW).unwrap();
    assert_ne!(theirs.job_id, mine.job_id);
    assert!(store.status("alice", &mine.job_id).is_ok());
}

#[test]
fn the_limits_refuse_what_does_not_fit() {
    let limits = Limits {
        max_active_per_owner: 2,
        max_jobs: 3,
        ..Limits::default()
    };
    let (store, _dir) = open("limits", limits);
    store.submit("alice", &submit(1), NOW).unwrap();
    store.submit("alice", &submit(2), NOW).unwrap();
    assert!(matches!(
        store.submit("alice", &submit(3), NOW),
        Err(JobError::Limit(_))
    ));
    // Another owner has room, until the store itself is full.
    store.submit("bob", &submit(1), NOW).unwrap();
    assert!(matches!(
        store.submit("carol", &submit(1), NOW),
        Err(JobError::Limit(_))
    ));
}

#[test]
fn an_invalid_submission_stores_nothing() {
    let (store, dir) = open("invalid", Limits::default());
    let mut tiny = submit(1);
    tiny.scene.width = 4;
    assert!(matches!(
        store.submit("alice", &tiny, NOW),
        Err(JobError::Invalid(_))
    ));
    let mut aces = submit(2);
    aces.color_space = WireColorSpace::AcesCg;
    assert!(matches!(
        store.submit("alice", &aces, NOW),
        Err(JobError::Invalid(_))
    ));
    let mut huge = submit(3);
    huge.scene.width = 8192;
    huge.scene.height = 8192;
    assert!(matches!(
        store.submit("alice", &huge, NOW),
        Err(JobError::Invalid(_))
    ));
    let mut many = submit(4);
    many.samples = MAX_JOB_SAMPLES;
    assert!(store.submit("alice", &many, NOW).is_ok());
    assert_eq!(store.list("alice").len(), 1);
    assert_eq!(
        fs::read_dir(dir.path()).unwrap().count(),
        2,
        "one job, two files"
    );
}

#[test]
fn the_queue_runs_oldest_first_and_a_job_runs_once() {
    let (store, _dir) = open("queue", Limits::default());
    let a = store.submit("alice", &submit(1), NOW).unwrap();
    let b = store.submit("alice", &submit(2), NOW + 1).unwrap();
    let stop = AtomicBool::new(false);
    let first = store.claim_next(&stop, Duration::from_millis(10)).unwrap();
    assert_eq!(first.id, a.job_id);
    assert_eq!(
        store.status("alice", &a.job_id).unwrap().phase,
        JobPhase::Running
    );
    store.finish_failed(&first.id, "no luck", NOW + 2);
    let second = store.claim_next(&stop, Duration::from_millis(10)).unwrap();
    assert_eq!(second.id, b.job_id);
    // Nothing else is waiting: the wait ends with None, not a second claim of a running job.
    assert!(store.claim_next(&stop, Duration::from_millis(10)).is_none());
    let failed = store.status("alice", &a.job_id).unwrap();
    assert_eq!(failed.phase, JobPhase::Failed);
    assert_eq!(failed.note, "no luck");
    assert_eq!(failed.finished_unix, Some(NOW + 2));
    stop.store(true, Ordering::Release);
    assert!(store.claim_next(&stop, Duration::from_millis(10)).is_none());
}

#[test]
fn a_finished_job_hands_out_its_picture_until_it_expires() {
    let limits = Limits {
        retention_secs: 100,
        ..Limits::default()
    };
    let (store, dir) = open("result", limits);
    let info = store.submit("alice", &submit(1), NOW).unwrap();
    assert!(matches!(
        store.result("alice", &info.job_id),
        Err(JobError::State(_))
    ));
    let stop = AtomicBool::new(false);
    let claim = store.claim_next(&stop, Duration::from_millis(10)).unwrap();
    store.set_progress(&claim.id, 4);
    assert_eq!(store.status("alice", &info.job_id).unwrap().samples_done, 4);
    let png = b"\x89PNG fake".to_vec();
    store
        .finish_done(&claim.id, &png, String::new(), NOW + 10)
        .unwrap();

    let done = store.status("alice", &info.job_id).unwrap();
    assert_eq!(done.phase, JobPhase::Done);
    assert_eq!(done.samples_done, 8, "a finished job reports every sample");
    assert_eq!(done.result_len, Some(u32::try_from(png.len()).unwrap()));
    assert_eq!(done.expires_unix, Some(NOW + 110));
    let (info_again, bytes) = store.result("alice", &info.job_id).unwrap();
    assert_eq!(info_again, done);
    assert_eq!(bytes, png);

    assert_eq!(store.purge_expired(NOW + 109), 0);
    assert_eq!(store.purge_expired(NOW + 110), 1);
    assert_eq!(store.status("alice", &info.job_id), Err(JobError::Unknown));
    assert_eq!(
        fs::read_dir(dir.path()).unwrap().count(),
        0,
        "every file of the job is gone"
    );
}

#[test]
fn cancelling_a_queued_job_ends_it_and_a_running_one_raises_its_flag() {
    let (store, _dir) = open("cancel", Limits::default());
    let queued = store.submit("alice", &submit(1), NOW).unwrap();
    let running = store.submit("alice", &submit(2), NOW + 1).unwrap();
    let stop = AtomicBool::new(false);
    let claim = store.claim_next(&stop, Duration::from_millis(10)).unwrap();
    assert_eq!(claim.id, queued.job_id);
    // The first job is running; the second is still queued and cancels at once.
    let cancelled = store.cancel("alice", &running.job_id, NOW + 2).unwrap();
    assert_eq!(cancelled.phase, JobPhase::Cancelled);
    assert!(store.claim_next(&stop, Duration::from_millis(10)).is_none());
    // The running one only gets its flag; the executor ends it.
    assert!(!claim.cancel.load(Ordering::Acquire));
    let info = store.cancel("alice", &queued.job_id, NOW + 3).unwrap();
    assert_eq!(info.phase, JobPhase::Running);
    assert!(claim.cancel.load(Ordering::Acquire));
    store.finish_cancelled(&claim.id, NOW + 4);
    assert_eq!(
        store.status("alice", &queued.job_id).unwrap().phase,
        JobPhase::Cancelled
    );
    // An ended job cannot be cancelled again, and a running one cannot be deleted.
    assert!(matches!(
        store.cancel("alice", &queued.job_id, NOW + 5),
        Err(JobError::State(_))
    ));
    assert!(store.delete("alice", &queued.job_id).is_ok());
}

#[test]
fn a_running_job_cannot_be_deleted() {
    let (store, _dir) = open("delete-running", Limits::default());
    let info = store.submit("alice", &submit(1), NOW).unwrap();
    let stop = AtomicBool::new(false);
    let _claim = store.claim_next(&stop, Duration::from_millis(10)).unwrap();
    assert!(matches!(
        store.delete("alice", &info.job_id),
        Err(JobError::State(_))
    ));
}

#[test]
fn a_restart_requeues_what_was_running_and_keeps_what_was_done() {
    let dir = TempDir::new("restart");
    let (ran, waiting, finished);
    {
        let store = JobStore::open(dir.path(), Limits::default(), NOW).unwrap();
        finished = store.submit("alice", &submit(2), NOW).unwrap();
        ran = store.submit("alice", &submit(1), NOW + 1).unwrap();
        waiting = store.submit("alice", &submit(3), NOW + 2).unwrap();
        let stop = AtomicBool::new(false);
        // `finished` completes; `ran` stays Running.
        let first = store.claim_next(&stop, Duration::from_millis(10)).unwrap();
        assert_eq!(first.id, finished.job_id);
        store
            .finish_done(&first.id, b"png", String::new(), NOW + 3)
            .unwrap();
        let claim = store.claim_next(&stop, Duration::from_millis(10)).unwrap();
        assert_eq!(claim.id, ran.job_id);
        store.set_progress(&claim.id, 5);
    }
    let store = JobStore::open(dir.path(), Limits::default(), NOW + 100).unwrap();
    let requeued = store.status("alice", &ran.job_id).unwrap();
    assert_eq!(requeued.phase, JobPhase::Queued);
    assert_eq!(requeued.samples_done, 0);
    assert_eq!(requeued.note, RESTART_NOTE);
    assert_eq!(
        store.status("alice", &finished.job_id).unwrap().phase,
        JobPhase::Done
    );
    assert_eq!(store.result("alice", &finished.job_id).unwrap().1, b"png");
    // The queue is rebuilt oldest first: the interrupted job, then the one that never ran. The
    // store runs one job at a time, so the second is claimed once the first has ended.
    let stop = AtomicBool::new(false);
    let again = store.claim_next(&stop, Duration::from_millis(10)).unwrap();
    assert_eq!(again.id, ran.job_id);
    assert!(
        store.claim_next(&stop, Duration::from_millis(10)).is_none(),
        "nothing else is claimed while the requeued job runs"
    );
    store
        .finish_done(&again.id, b"png", String::new(), NOW + 101)
        .unwrap();
    assert_eq!(
        store
            .claim_next(&stop, Duration::from_millis(10))
            .unwrap()
            .id,
        waiting.job_id
    );
    // Ownership survived the restart.
    assert_eq!(store.status("bob", &ran.job_id), Err(JobError::Unknown));
}

fn sample_record(state: JobState) -> Record {
    Record {
        owner: "certificate:ab".to_owned(),
        state,
        samples_done: 8,
        samples_total: 8,
        width: 16,
        height: 16,
        label: "Round \"brilliant\"".to_owned(),
        created_unix: NOW,
        finished_unix: Some(NOW + 1),
        result_len: Some(1234),
        note: "a note".to_owned(),
        asset_len: 0,
        unpublished_len: 0,
        removing: false,
        leftover: false,
        checkpoint_losses: Vec::new(),
    }
}

#[test]
fn the_state_file_round_trips_every_field() {
    let record = sample_record(JobState::Done);
    let back = state_from_text(&state_to_text(&record)).unwrap();
    assert_eq!(back.owner, record.owner);
    assert_eq!(back.state, record.state);
    assert_eq!(back.label, record.label);
    assert_eq!(back.finished_unix, record.finished_unix);
    assert_eq!(back.result_len, record.result_len);
    assert_eq!(back.note, record.note);
    for bad in [
        "",
        "{}",
        r#"{"format": 2}"#,
        r#"{"format": 1, "owner": "x", "state": "nope"}"#,
    ] {
        assert!(
            matches!(state_from_text(bad), Err(StateReadError::Invalid)),
            "{bad}"
        );
    }
    assert!(matches!(
        state_from_text(r#"{"format": 3}"#),
        Err(StateReadError::Newer(3))
    ));
}

/// The state file keeps which pixels each checkpoint lost, and a file
/// without the field reads as none. Fails when the field is not written, not read, or required,
/// or when a run outside the picture is accepted.
#[test]
fn the_state_file_keeps_the_lost_pixels_of_its_checkpoints() {
    let record = Record {
        checkpoint_losses: vec![
            CheckpointLoss {
                done: 4,
                pixels: [0, 1, 2, 9].into(),
            },
            CheckpointLoss {
                done: 8,
                pixels: [255].into(),
            },
        ],
        ..sample_record(JobState::Running)
    };
    let mut value: Value = serde_json::from_str(&state_to_text(&record)).unwrap();
    assert_eq!(
        value["checkpoint_losses"][0]["pixels"],
        serde_json::json!([[0, 3], [9, 1]])
    );
    let back = state_from_text(&value.to_string()).unwrap();
    assert_eq!(back.checkpoint_losses, record.checkpoint_losses);

    // 16 x 16 pixels: the run ends past the last one.
    value["checkpoint_losses"][1]["pixels"] = serde_json::json!([[255, 2]]);
    assert_eq!(
        state_from_text(&value.to_string()).err(),
        Some(StateReadError::Invalid)
    );

    value.as_object_mut().unwrap().remove("checkpoint_losses");
    let older = state_from_text(&value.to_string()).unwrap();
    assert_eq!(older.checkpoint_losses, []);
}

#[test]
fn the_state_file_is_written_as_format_two_and_reads_format_one() {
    let record = Record {
        state: JobState::Queued,
        samples_done: 0,
        finished_unix: None,
        result_len: None,
        note: String::new(),
        ..sample_record(JobState::Queued)
    };
    let mut value: Value = serde_json::from_str(&state_to_text(&record)).unwrap();
    assert_eq!(value["format"], 2);
    value["format"] = serde_json::json!(1);
    assert!(state_from_text(&value.to_string()).is_ok());
    value["format"] = serde_json::json!(3);
    assert_eq!(
        state_from_text(&value.to_string()).err(),
        Some(StateReadError::Newer(3))
    );
    value["format"] = serde_json::json!(0);
    assert_eq!(
        state_from_text(&value.to_string()).err(),
        Some(StateReadError::Invalid)
    );
}

/// A format-1 store (a job file without the backdrop marker, holding the White card level 8.0)
/// reads back as the White tray of the file's own preset and pose, not as an 8.0 emitter.
#[test]
fn a_format_one_store_converts_its_card_level_to_the_tray_on_read() {
    let (store, dir) = open("legacy-card", Limits::default());
    let info = store.submit("alice", &submit(7), NOW).unwrap();
    drop(store);
    // Rewrite both files in the format 1 layout.
    let job_path = dir.join(job_file_name(&info.job_id));
    let mut job: Value = serde_json::from_str(&fs::read_to_string(&job_path).unwrap()).unwrap();
    assert!(
        job.as_object_mut()
            .unwrap()
            .remove("scene_backdrop_model")
            .is_some()
    );
    job["scene"]["backdrop"] = serde_json::json!(8.0);
    fs::write(&job_path, job.to_string()).unwrap();
    let state_path = dir.join(state_file_name(&info.job_id));
    let mut state: Value = serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
    state["format"] = serde_json::json!(1);
    fs::write(&state_path, state.to_string()).unwrap();

    let store = JobStore::open(dir.path(), Limits::default(), NOW).unwrap();
    assert_eq!(store.list("alice").len(), 1, "a format-1 state is read");
    let (loaded, _) = store.load_job(&info.job_id).unwrap();
    let reference = scene(16, 16);
    let expected = pleochroma::render_setup::Backdrop::White.resolve(
        reference.lighting_preset,
        reference.light_yaw,
        reference.light_pitch,
    );
    assert_eq!(loaded.scene.backdrop.to_bits(), expected.to_bits());
    assert!(loaded.scene.backdrop < 8.0);
    assert_eq!(
        loaded.scene_backdrop_model,
        pleochroma_render_jobs::job::BACKDROP_MODEL_TRAY
    );
}

/// A submission lit by `preset` with a lit backdrop and the given tray options.
fn tray_submit(
    token: u8,
    preset: LightingPreset,
    stone_shadow: bool,
    tray_reflection: f32,
) -> JobSubmit {
    let mut request = submit(token);
    request.scene.lighting_preset = preset;
    request.scene.backdrop = 0.9;
    request.scene.stone_shadow = stone_shadow;
    request.scene.tray_reflection = tray_reflection;
    request
}

/// The options of the job the store hands to the executor, and what reading it switched off.
fn loaded_options(store: &JobStore, id: &JobId) -> (bool, f32, u32, ReadNotes) {
    let (job, read) = store.load_job(id).expect("the job reads");
    (
        job.scene.stone_shadow,
        job.scene.tray_reflection,
        job.format,
        read,
    )
}

/// The job file of a submission never holds a tray option its lighting does not take. A
/// submission that asks for one is refused with the scene check's sentence before a file or a
/// record exists; one under the Light Tent is stored with both, once per token. Fails when
/// such a submission is stored, cleaned without a word, or refused after a write.
#[test]
fn a_job_file_never_carries_a_tray_option_out_of_scope() {
    let (store, dir) = open("tray-scope", Limits::default());
    let files = || fs::read_dir(dir.path()).unwrap().count();
    let before = files();
    for (token, shadow, reflection, sentence) in [
        (
            41,
            true,
            0.0,
            "Stone shadow needs a studio light with a backdrop.",
        ),
        (
            42,
            false,
            0.04,
            "Tray reflection needs a studio light with a backdrop.",
        ),
        (
            43,
            true,
            0.04,
            "Stone shadow needs a studio light with a backdrop.",
        ),
    ] {
        let request = tray_submit(token, LightingPreset::IsoHemisphere, shadow, reflection);
        assert_eq!(
            store.submit("alice", &request, NOW),
            Err(JobError::Invalid(sentence.to_owned()))
        );
        assert_eq!(files(), before, "nothing was written");
        assert_eq!(store.list("alice"), []);
        // The builder itself cleans and stamps what is left, like every writer of a job.
        let built = job_file(&[token; 16], &request, NOW).expect("builds");
        assert!(!built.scene.stone_shadow);
        assert_eq!(built.scene.tray_reflection.to_bits(), 0.0_f32.to_bits());
        assert_eq!(built.format, 1);
    }

    let request = tray_submit(44, LightingPreset::LightTent, true, 0.04);
    let info = store.submit("alice", &request, NOW).expect("stored");
    let again = store.submit("alice", &request, NOW + 1).expect("retried");
    assert_eq!(again, info);
    assert_eq!(store.list("alice").len(), 1);
    assert_eq!(
        loaded_options(&store, &info.job_id),
        (true, 0.04, 4, ReadNotes::default())
    );
}

/// A stored job that holds both tray options under the Grading tray is recovered,
/// queued, and read without them on every start; its file is left untouched.
#[test]
fn a_stored_grading_tray_job_is_recovered_without_its_tray_options() {
    let (store, dir) = open("tray-recovery", Limits::default());
    let request = tray_submit(45, LightingPreset::LightTent, true, 0.04);
    let info = store.submit("alice", &request, NOW).expect("stored");
    drop(store);
    let path = dir.join(job_file_name(&info.job_id));
    let mut job: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    job["scene"]["lighting_preset"] = serde_json::to_value(LightingPreset::IsoHemisphere).unwrap();
    let old = job.to_string();
    fs::write(&path, &old).unwrap();

    for start in 0..2 {
        let store = JobStore::open(dir.path(), Limits::default(), NOW + start).unwrap();
        let status = store.status("alice", &info.job_id).expect("kept");
        assert_eq!(status.phase, JobPhase::Queued);
        assert_eq!(
            loaded_options(&store, &info.job_id),
            (
                false,
                0.0,
                1,
                ReadNotes {
                    shadow_dropped: true,
                    reflection_dropped: true,
                }
            )
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
    }
}

/// The bits of the forward, right and up vectors of the camera at `scene`'s pose.
fn camera_basis(scene: &SceneState) -> [u32; 9] {
    let camera = Camera::new(scene.yaw, scene.pitch, scene.distance, 42.0).expect("a valid pose");
    let [f, r, u] = [camera.forward, camera.right, camera.up];
    [f.x, f.y, f.z, r.x, r.y, r.z, u.x, u.y, u.z].map(f32::to_bits)
}

/// A submitted job keeps the bits of its camera pitch, and with them its camera, through
/// two starts of the server: 1.48 and its neighbors, both poles and ordinary views. Fails when the worker takes one of them for another angle.
#[test]
fn a_submitted_job_keeps_its_camera_through_two_starts() {
    let stop = 1.48_f32;
    let pole = std::f32::consts::FRAC_PI_2;
    let pitches = [
        stop,
        -stop,
        stop.next_up(),
        stop.next_down(),
        (-stop).next_up(),
        (-stop).next_down(),
        0.0,
        0.7,
        pole,
        -pole,
    ];
    let limits = Limits::default();
    let dir = TempDir::new("pitch");
    let mut jobs = Vec::new();
    let store = JobStore::open(dir.path(), limits, NOW).unwrap();
    for (token, pitch) in (60_u8..).zip(pitches) {
        let mut request = submit(token);
        request.scene.pitch = pitch;
        let owner = format!("owner {token}");
        let info = store.submit(&owner, &request, NOW).expect("stored");
        jobs.push((info.job_id, pitch, camera_basis(&request.scene)));
    }
    drop(store);
    for start in 1..3 {
        let store = JobStore::open(dir.path(), limits, NOW + start).unwrap();
        for (id, pitch, basis) in &jobs {
            let (job, _) = store.load_job(id).expect("reads");
            assert_eq!(job.scene.pitch.to_bits(), pitch.to_bits(), "{pitch}");
            assert_eq!(camera_basis(&job.scene), *basis, "{pitch}");
        }
    }
}

#[test]
fn a_ray_submission_keeps_the_engine_and_uses_job_format_two() {
    let mut submit = submit(91);
    submit.scene.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
    submit.scene.engine.ray.aa_taps = 8;
    submit.samples = 8;
    let (store, _dir) = open("ray-format", Limits::default());
    let info = store.submit("alice", &submit, NOW).unwrap();
    let (file, _) = store.load_job(&info.job_id).unwrap();
    assert_eq!(file.format, 2);
    assert_eq!(file.engine, submit.scene.engine);
    assert_eq!(file.scene.engine, submit.scene.engine);
}
