//! Saved sums that must not be gone on from, through the executor and the real files: a layout
//! that says nothing of what was rendered, another recipe or other inputs, in every state a job
//! can be left in; a later layout; and the picture a discarded or recovered job ends in.

use super::{
    checkpoint_tests::{Job, Plan, contribution, execute_once, expected, inputs_of},
    *,
};
use crate::{
    jobs::{
        Limits,
        render::{accumulate, accumulate_with},
        store::{DISCARDED_NOTE, LATER_FORMAT_NOTE, RESUME_NOTE},
    },
    render_core::whitted::TraceOutcome,
    test_support::{TempDir, scene, tilted_scene, trace::assert_lit_about_the_viewer},
};
use pleochroma::{optics::raytracer::LightingPreset, renderer::gpu_backend::GpuBackend};
use pleochroma_net::messages::{JobSubmit, WireColorSpace};
use std::cell::{Cell, RefCell};

/// A sum no clean render comes near.
fn distinct_sum() -> Vec<Vec3> {
    (0..256_u16)
        .map(|pixel| Vec3::splat(1000.0 + f32::from(pixel)))
        .collect()
}

/// Writes the layout that says nothing of what was rendered, holding `done` samples of
/// [`distinct_sum`].
fn write_unverifiable(job: &Job, done: u32) {
    let mut bytes = b"PCK1".to_vec();
    for number in [16, 16, done] {
        bytes.extend(number.to_le_bytes());
    }
    for pixel in distinct_sum() {
        bytes.extend(pixel.to_array().into_iter().flat_map(f32::to_le_bytes));
    }
    std::fs::write(job.file(), bytes).unwrap();
}

fn state_path(job: &Job) -> std::path::PathBuf {
    job.dir.join(format!("{}.state.json", job_id_hex(&job.id)))
}

/// Puts the state file of `job` into `state` with `done` samples claimed.
fn rewrite_state(job: &Job, state: &str, done: u32) {
    let text = std::fs::read_to_string(state_path(job)).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value["state"] = serde_json::json!(state);
    value["samples_done"] = serde_json::json!(done);
    std::fs::write(state_path(job), value.to_string()).unwrap();
}

fn claim(store: &JobStore) -> JobId {
    store
        .claim_next(&AtomicBool::new(false), Duration::from_millis(5))
        .unwrap()
        .id
}

/// An unverifiable sum, partly or fully sampled, is discarded from a running, a paused and
/// a waiting job; two starts report no saved samples and no lost pixels, and the run that
/// follows starts at sample 0 and ends in the clean sum. Fails if a start keeps the claim, the
/// file or the lost pixels, or the render takes the old sum.
#[test]
fn an_unverifiable_sum_is_discarded_from_every_state() {
    for state in ["running", "paused", "queued"] {
        for done in [3_u32, 8] {
            let name = format!("unverifiable-{state}-{done}");
            let (job, store) = Job::new(&name, 8);
            if state == "running" {
                claim(&store);
            }
            store
                .save_checkpoint_losses(&job.id, done, &BTreeSet::from([5]))
                .unwrap();
            drop(store);
            rewrite_state(&job, state, done);
            write_unverifiable(&job, done);
            for _ in 0..2 {
                let info = job.status(&job.open());
                assert_eq!(
                    (info.phase, info.samples_done, info.note.as_str()),
                    (JobPhase::Queued, 0, DISCARDED_NOTE),
                    "{name}"
                );
                assert!(!job.file().exists(), "{name}");
                let text = std::fs::read_to_string(state_path(&job)).unwrap();
                assert!(!text.contains("checkpoint_losses"), "{name}: {text}");
            }
            let run = execute_once(&job, &job.open(), &Plan::default());
            assert_eq!(run.ranges, [(0, 8)], "{name}");
            assert_eq!(run.sum, Some(expected(8)), "{name}");
        }
    }
}

/// What one run through the executor saw: the samples claimed when the observer first heard of
/// the job, the traced ranges and the finished sum.
struct Watched {
    claimed_at_start: Option<u32>,
    ranges: Vec<(u32, u32)>,
    sum: Option<Vec<Vec3>>,
}

/// Runs one claim of `job`, asking the store for its progress as the observer is told.
fn run_watched(store: &JobStore) -> Watched {
    let stop = AtomicBool::new(false);
    let claimed = RefCell::new(Vec::new());
    let ranges = RefCell::new(Vec::new());
    let sum = RefCell::new(None);
    let on_change = |id: &JobId| {
        claimed
            .borrow_mut()
            .push(store.status("alice", id).unwrap().samples_done);
        if claimed.borrow().len() == 2 {
            stop.store(true, Ordering::Release);
        }
    };
    run_with(store, &stop, &on_change, &|| true, &|_, _, hooks| {
        let mut trace = |range: (u32, u32), part: &mut [Vec3], _: &mut BTreeSet<u32>| {
            ranges.borrow_mut().push(range);
            part.fill(Vec3::ZERO);
            for sample in range.0..range.0 + range.1 {
                let sample = u16::try_from(sample).unwrap();
                for (pixel, total) in (0..256_u16).zip(part.iter_mut()) {
                    *total += contribution(sample, pixel);
                }
            }
            TraceOutcome::Done
        };
        let mut lost = BTreeSet::new();
        match accumulate_with((16, 16), 8, (hooks, &mut lost), &mut trace) {
            Ok(total) => {
                *sum.borrow_mut() = Some(total);
                Outcome::Done(vec![1], String::new())
            }
            Err(outcome) => outcome,
        }
    });
    Watched {
        claimed_at_start: claimed.borrow().first().copied(),
        ranges: ranges.into_inner(),
        sum: sum.into_inner(),
    }
}

/// A job that waits in a running store, past start-up recovery, is settled when it is
/// taken: a sum of the old layout, of another recipe or of other inputs is gone before the
/// observer is told of any progress, also when it claims every sample; a matching one goes on at
/// its index. Fails if only start-up recovery looks, or if the complete count is taken without
/// the check.
#[test]
fn a_sum_put_in_front_of_a_waiting_job_is_settled_when_it_is_taken() {
    for (case, done) in [
        ("unverifiable", 8),
        ("recipe", 8),
        ("inputs", 8),
        ("unverifiable", 3),
        ("matching", 3),
    ] {
        let (job, store) = Job::new(&format!("waiting-{case}-{done}"), 8);
        let own = inputs_of(&store, &job.id);
        match case {
            "unverifiable" => write_unverifiable(&job, done),
            "recipe" => {
                store
                    .save_checkpoint(&job.id, &own, (16, 16), done, &distinct_sum())
                    .unwrap();
                let mut bytes = std::fs::read(job.file()).unwrap();
                bytes[16] = bytes[16].wrapping_add(1);
                std::fs::write(job.file(), bytes).unwrap();
            }
            "inputs" => {
                let mut other = store.load_job(&job.id).unwrap().0;
                other.scene.exposure += 0.5;
                let other = RenderIdentity::of(&other).unwrap();
                store
                    .save_checkpoint(&job.id, &other, (16, 16), done, &distinct_sum())
                    .unwrap();
            }
            _ => job.save(&store, u16::try_from(done).unwrap()),
        }
        store.set_progress(&job.id, done);
        let run = run_watched(&store);
        let (claimed, ranges) = if case == "matching" {
            (done, vec![(done, 8 - done)])
        } else {
            (0, vec![(0, 8)])
        };
        assert_eq!(run.claimed_at_start, Some(claimed), "{case} {done}");
        assert_eq!(run.ranges, ranges, "{case} {done}");
        assert_eq!(run.sum, Some(expected(8)), "{case} {done}");
    }
}

/// A file of a later layout is kept as it is, whether start-up recovery meets it or the
/// job is taken first: the job waits, says why, traces nothing and does not hold up the next.
/// Fails if the file is removed or written over, the job fails and takes it with it, or it goes
/// on counting samples nothing here can read.
#[test]
fn a_later_layout_is_kept_and_its_job_waits() {
    const LATER: &[u8] = b"PCK3 of a layout this build does not know";
    for restart in [false, true] {
        let (job, store) = Job::new(&format!("later-{restart}"), 8);
        if restart {
            claim(&store);
        }
        std::fs::write(job.file(), LATER).unwrap();
        let store = if restart {
            drop(store);
            for _ in 0..2 {
                let info = job.status(&job.open());
                assert_eq!(
                    (info.phase, info.samples_done, info.note.as_str()),
                    (JobPhase::Queued, 0, LATER_FORMAT_NOTE)
                );
                assert_eq!(std::fs::read(job.file()).unwrap(), LATER);
            }
            job.open()
        } else {
            // What the store counted for the file that stood there before.
            store.set_progress(&job.id, 5);
            store
        };
        let request = JobSubmit {
            client_token: [2; 16],
            label: "Next".to_owned(),
            scene: scene(16, 16),
            samples: 8,
            color_space: WireColorSpace::Srgb,
        };
        let next = store.submit("alice", &request, unix_now()).unwrap().job_id;
        let run = execute_once(&job, &store, &Plan::default());
        assert_eq!(run.ranges, [], "{restart}");
        assert_eq!(run.saves, [] as [u32; 0], "{restart}");
        let info = job.status(&store);
        assert_eq!(
            (info.phase, info.samples_done, info.note.as_str()),
            (JobPhase::Queued, 0, LATER_FORMAT_NOTE)
        );
        assert_eq!(std::fs::read(job.file()).unwrap(), LATER);
        assert_eq!(claim(&store), next);
    }
}

/// A finished job keeps its picture whatever old progress lies beside it.
#[test]
fn a_finished_job_keeps_its_picture_beside_old_progress() {
    let (job, store) = Job::new("finished-old-progress", 8);
    claim(&store);
    store
        .finish_done(&job.id, b"png", String::new(), unix_now())
        .unwrap();
    write_unverifiable(&job, 8);
    drop(store);
    let again = job.open();
    assert_eq!(job.status(&again).phase, JobPhase::Done);
    assert_eq!(again.result("alice", &job.id).unwrap().1, b"png");
    assert!(!job.file().exists());
}

/// A job stored under the Grading tray with the Stone Shadow renders without it, so the
/// sum saved with it is discarded, whether it names the old inputs or none. Two starts say so,
/// the stored job file stays, the run starts at sample 0 and the finished job says what was
/// switched off. Fails if the file's text or token, and not what renders, decides the resume.
#[test]
fn a_sum_saved_with_a_dropped_tray_option_is_discarded() {
    for named in [true, false] {
        let (job, store) = Job::new(&format!("tray-resume-{named}"), 8);
        let path = job.dir.join(format!("{}.job.json", job_id_hex(&job.id)));
        let mut value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        value["scene"]["lighting_preset"] =
            serde_json::to_value(LightingPreset::IsoHemisphere).unwrap();
        value["scene"]["backdrop"] = serde_json::json!(0.9);
        value["scene"]["stone_shadow"] = serde_json::json!(true);
        value["format"] = serde_json::json!(3);
        std::fs::write(&path, value.to_string()).unwrap();
        let stored = std::fs::read(&path).unwrap();
        claim(&store);
        let mut shadowed = store.load_job(&job.id).unwrap().0;
        assert!(!shadowed.scene.stone_shadow, "premise: switched off");
        shadowed.scene.stone_shadow = true;
        let shadowed = RenderIdentity::of(&shadowed).unwrap();
        assert_ne!(shadowed, inputs_of(&store, &job.id));
        if named {
            store
                .save_checkpoint(&job.id, &shadowed, (16, 16), 3, &distinct_sum())
                .unwrap();
        } else {
            write_unverifiable(&job, 3);
        }
        drop(store);
        for _ in 0..2 {
            let info = job.status(&job.open());
            assert_eq!((info.samples_done, info.note.as_str()), (0, DISCARDED_NOTE));
            assert!(!job.file().exists());
            assert_eq!(std::fs::read(&path).unwrap(), stored);
        }
        let store = job.open();
        let run = execute_once(&job, &store, &Plan::default());
        assert_eq!(run.ranges, [(0, 8)]);
        assert_eq!(run.sum, Some(expected(8)));
        let info = job.status(&store);
        assert_eq!(
            (info.phase, info.note.as_str()),
            (
                JobPhase::Done,
                "Stone Shadow was switched off: the Grading tray does not take it."
            )
        );
    }
}

fn lane() -> RenderLane {
    RenderLane {
        gpu: Arc::new(GpuBackend::disabled()),
        threads: 2,
        prefer_gpu: false,
    }
}

/// Renders the one waiting job of `store` with the production renderer; its picture.
fn render_for_real(store: &JobStore, id: &JobId) -> Vec<u8> {
    let stop = AtomicBool::new(false);
    let heard = Cell::new(0_u32);
    let on_change = |_: &JobId| {
        heard.set(heard.get() + 1);
        if heard.get() == 2 {
            stop.store(true, Ordering::Release);
        }
    };
    run_with(store, &stop, &on_change, &|| true, &|_, job, hooks| {
        render_job(job, &lane(), None, hooks)
    });
    store.result("alice", id).unwrap().1
}

/// After old progress is discarded, partly or fully sampled, the production renderer ends
/// in the bytes of a job that never had any. Fails if one sample of the old sum survives.
#[test]
fn a_discarded_job_ends_in_the_picture_of_a_clean_one() {
    let (clean, store) = Job::new("picture-clean", 8);
    let want = render_for_real(&store, &clean.id);
    for done in [3, 8] {
        let (job, store) = Job::new(&format!("picture-discarded-{done}"), 8);
        claim(&store);
        drop(store);
        write_unverifiable(&job, done);
        drop(job.open());
        let store = job.open();
        assert_eq!(render_for_real(&store, &job.id), want, "{done}");
    }
}

/// A tilted job under the Contrast view, stopped after its first slice and gone on
/// after a restart, adds up to the frame lit about its camera. Fails if a slice before or after
/// the restart is lit as fixed to the stone.
#[test]
fn a_recovered_job_is_lit_about_its_camera() {
    let dir = TempDir::new("recovered-tilted");
    let store = JobStore::open(dir.path(), Limits::default(), unix_now()).unwrap();
    let tilted = tilted_scene(LightingPreset::Aset);
    let request = JobSubmit {
        client_token: [7; 16],
        label: "Tilted".to_owned(),
        scene: tilted.clone(),
        samples: 128,
        color_space: WireColorSpace::Srgb,
    };
    let id = store.submit("alice", &request, unix_now()).unwrap().job_id;
    let sum = RefCell::new(None);
    let run = |store: &JobStore, stop_at: Option<u32>| {
        let stop = AtomicBool::new(false);
        run_with(store, &stop, &|_| {}, &|| true, &|_, job, hooks| {
            let tray = assets::resolve_tray(&job.scene, None, hooks.cancel).unwrap();
            let progress = |done| {
                (hooks.progress)(done);
                if stop_at == Some(done) {
                    hooks.stop.store(true, Ordering::Release);
                }
            };
            let watched = Hooks {
                cancel: hooks.cancel,
                stop: hooks.stop,
                progress: &progress,
                checkpoints: hooks.checkpoints,
                save_every: hooks.save_every,
            };
            let mut lost = BTreeSet::new();
            let ended = accumulate(&job.scene, &tray, &lane(), 128, (&watched, &mut lost));
            match ended {
                Ok(total) => {
                    *sum.borrow_mut() = Some(total);
                    hooks.stop.store(true, Ordering::Release);
                    Outcome::Done(vec![1], String::new())
                }
                Err(outcome) => outcome,
            }
        });
    };
    run(&store, Some(64));
    drop(store);
    let again = JobStore::open(dir.path(), Limits::default(), unix_now()).unwrap();
    let info = again.status("alice", &id).unwrap();
    assert_eq!((info.samples_done, info.note.as_str()), (64, RESUME_NOTE));
    run(&again, None);
    let sum = sum.borrow().clone().expect("the job reached its end");
    assert_lit_about_the_viewer(&sum, &tilted, (0, 128), "recovered");
}
