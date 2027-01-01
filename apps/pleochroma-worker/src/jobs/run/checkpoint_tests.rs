//! The executor and the real checkpoint files together: what a restart reports for a damaged
//! checkpoint and where the first slice then starts, and what a job claims after a save failed.

use super::*;
use crate::{
    jobs::{
        Limits,
        render::accumulate_with,
        store::{DISCARDED_NOTE, RESUME_NOTE, SAVE_FAILED_NOTE, UNREADABLE_NOTE},
    },
    render_core::whitted::TraceOutcome,
    test_support::{TempDir, scene},
};
use pleochroma_net::messages::{JobInfo, JobSubmit, WireColorSpace};
use std::{cell::RefCell, collections::BTreeSet, path::PathBuf};

const PIXELS: u16 = 256;
/// The length of the checkpoint header; the first pixel follows it.
const HEADER: usize = 52;

/// What sample `sample` adds to pixel `pixel`: small whole numbers, so every sum is exact and a
/// skipped or repeated range shows in it.
pub(super) fn contribution(sample: u16, pixel: u16) -> Vec3 {
    Vec3::new(
        f32::from(sample) + f32::from(pixel),
        1.0,
        f32::from(sample % 7),
    )
}

/// The sum of the samples `0..samples`, one by one.
pub(super) fn expected(samples: u16) -> Vec<Vec3> {
    (0..PIXELS)
        .map(|pixel| (0..samples).map(|sample| contribution(sample, pixel)).sum())
        .collect()
}

/// A store holding one 16 x 16 job of `samples` samples.
pub(super) struct Job {
    pub(super) dir: TempDir,
    pub(super) id: JobId,
    samples: u16,
}

/// What a checkpoint of job `id` of `store` must belong to.
pub(super) fn inputs_of(store: &JobStore, id: &JobId) -> RenderIdentity {
    RenderIdentity::of(&store.load_job(id).unwrap().0).unwrap()
}

impl Job {
    pub(super) fn new(name: &str, samples: u16) -> (Self, JobStore) {
        let dir = TempDir::new(name);
        let store = JobStore::open(dir.path(), Limits::default(), unix_now()).unwrap();
        let request = JobSubmit {
            client_token: [1; 16],
            label: "Checkpointed".to_owned(),
            scene: scene(16, 16),
            samples: u32::from(samples),
            color_space: WireColorSpace::Srgb,
        };
        let id = store.submit("alice", &request, unix_now()).unwrap().job_id;
        (Self { dir, id, samples }, store)
    }

    pub(super) fn open(&self) -> JobStore {
        JobStore::open(self.dir.path(), Limits::default(), unix_now()).unwrap()
    }

    pub(super) fn status(&self, store: &JobStore) -> JobInfo {
        store.status("alice", &self.id).unwrap()
    }

    pub(super) fn file(&self) -> PathBuf {
        self.dir.join(format!("{}.acc", job_id_hex(&self.id)))
    }

    /// Claims the job, as an executor that then dies would, and saves its first `done` samples.
    pub(super) fn leave_running_with(&self, store: &JobStore, done: u16) {
        let stop = AtomicBool::new(false);
        store.claim_next(&stop, Duration::from_millis(5)).unwrap();
        self.save(store, done);
    }

    /// Saves the sum of the first `done` samples as this build saves it.
    pub(super) fn save(&self, store: &JobStore, done: u16) {
        let inputs = inputs_of(store, &self.id);
        store
            .save_checkpoint(
                &self.id,
                &inputs,
                (16, 16),
                u32::from(done),
                &expected(done),
            )
            .unwrap();
    }
}

/// How one run of the executor is disturbed.
#[derive(Default)]
pub(super) struct Plan {
    /// The stop is raised once this many samples are traced.
    stop_at: Option<u32>,
    /// A folder is put in the checkpoint file's place once this many samples are traced.
    block_at: Option<u32>,
    /// This many of the first saves report a failure.
    failing_saves: usize,
    /// Whether a failing save writes its file first, as a failed folder sync does.
    written_anyway: bool,
    /// The first sample of every slice that loses light (see the tracer of `execute_once`).
    lossy_slices: Vec<u32>,
}

/// What one run of the executor did.
#[derive(Default)]
pub(super) struct Run {
    /// The sample ranges traced, `(first, count)`.
    pub(super) ranges: Vec<(u32, u32)>,
    /// The sample count of every save that was tried.
    pub(super) saves: Vec<u32>,
    /// The sum of a run that reached the end.
    pub(super) sum: Option<Vec<Vec3>>,
    /// The pixels the job names as missing light when the run ended.
    lost: BTreeSet<u32>,
}

/// The store's checkpoints with the plan's failures in front.
struct Planned<'a> {
    inner: &'a dyn Checkpoints,
    plan: &'a Plan,
    saves: &'a RefCell<Vec<u32>>,
}

impl Checkpoints for Planned<'_> {
    fn load(&self, size: (u32, u32), samples_total: u32) -> io::Result<Option<Checkpoint>> {
        self.inner.load(size, samples_total)
    }

    fn save(
        &self,
        size: (u32, u32),
        done: u32,
        sum: &[Vec3],
        lost: &BTreeSet<u32>,
    ) -> io::Result<()> {
        let attempt = self.saves.borrow().len();
        self.saves.borrow_mut().push(done);
        if attempt >= self.plan.failing_saves {
            return self.inner.save(size, done, sum, lost);
        }
        if self.plan.written_anyway {
            self.inner.save(size, done, sum, lost)?;
        }
        Err(io::Error::other("the disk is full"))
    }
}

/// Runs the executor over `store` for one claim of the job, through the store's checkpoints.
pub(super) fn execute_once(job: &Job, store: &JobStore, plan: &Plan) -> Run {
    let stop = AtomicBool::new(false);
    let ranges = RefCell::new(Vec::new());
    let saves = RefCell::new(Vec::new());
    let sum = RefCell::new(None);
    let named = RefCell::new(BTreeSet::new());
    let notified = RefCell::new(0_u32);
    let on_change = |_: &JobId| {
        *notified.borrow_mut() += 1;
        // The second notice is the end of the job.
        if *notified.borrow() == 2 {
            stop.store(true, Ordering::Release);
        }
    };
    run_with(store, &stop, &on_change, &|| true, &|_, _, hooks| {
        let checkpoints = Planned {
            inner: hooks.checkpoints,
            plan,
            saves: &saves,
        };
        let progress = |done| {
            (hooks.progress)(done);
            if plan.block_at == Some(done) {
                let _ = std::fs::remove_file(job.file());
                std::fs::create_dir(job.file()).unwrap();
            }
            if plan.stop_at == Some(done) {
                hooks.stop.store(true, Ordering::Release);
            }
        };
        let planned = Hooks {
            cancel: hooks.cancel,
            stop: hooks.stop,
            progress: &progress,
            checkpoints: &checkpoints,
            save_every: hooks.save_every,
        };
        let mut trace = |range: (u32, u32), part: &mut [Vec3], lost: &mut BTreeSet<u32>| {
            ranges.borrow_mut().push(range);
            // A lossy slice loses light in the pixel its place in the job names.
            if plan.lossy_slices.contains(&range.0) {
                lost.insert(range.0 / 64);
            }
            part.fill(Vec3::ZERO);
            for sample in range.0..range.0 + range.1 {
                let sample = u16::try_from(sample).unwrap();
                for (pixel, total) in (0..PIXELS).zip(part.iter_mut()) {
                    *total += contribution(sample, pixel);
                }
            }
            TraceOutcome::Done
        };
        let mut lost = BTreeSet::new();
        let ended = accumulate_with(
            (16, 16),
            u32::from(job.samples),
            (&planned, &mut lost),
            &mut trace,
        );
        *named.borrow_mut() = lost;
        match ended {
            Ok(total) => {
                *sum.borrow_mut() = Some(total);
                Outcome::Done(vec![1], String::new())
            }
            Err(outcome) => outcome,
        }
    });
    Run {
        ranges: ranges.into_inner(),
        saves: saves.into_inner(),
        sum: sum.into_inner(),
        lost: named.into_inner(),
    }
}

/// A checkpoint of three samples with its header intact and its payload one
/// pixel short, one byte long or holding a NaN is reported as a restart by every start, and the
/// first slice begins at sample 0. The intact file resumes at sample 3 with its sum. Fails when
/// recovery reads the header only, or keeps a queued record's claim without reading the file
/// again (the second damage round).
#[test]
fn status_and_the_first_slice_agree_about_a_checkpoint_after_every_start() {
    type Damage = fn(&mut Vec<u8>);
    let cases: [(&str, Option<Damage>); 4] = [
        ("intact", None),
        ("short", Some(|bytes| bytes.truncate(bytes.len() - 12))),
        ("long", Some(|bytes| bytes.push(0))),
        (
            "nan",
            Some(|bytes| bytes[HEADER..HEADER + 4].copy_from_slice(&f32::NAN.to_le_bytes())),
        ),
    ];
    for (name, damage) in cases {
        // Damaged while the job was rendering, or later while it waited as resumable.
        for while_queued in [false, true] {
            let (job, store) = Job::new(&format!("ckpt-{name}-{while_queued}"), 8);
            job.leave_running_with(&store, 3);
            drop(store);
            if while_queued {
                let info = job.status(&job.open());
                assert_eq!((info.samples_done, info.note.as_str()), (3, RESUME_NOTE));
            }
            if let Some(damage) = damage {
                let mut bytes = std::fs::read(job.file()).unwrap();
                damage(&mut bytes);
                std::fs::write(job.file(), bytes).unwrap();
            }
            let (saved, note, ranges) = if damage.is_some() {
                (0, DISCARDED_NOTE, vec![(0, 8)])
            } else {
                (3, RESUME_NOTE, vec![(3, 5)])
            };
            for _ in 0..2 {
                let info = job.status(&job.open());
                assert_eq!(
                    (info.samples_done, info.note.as_str()),
                    (saved, note),
                    "{name}, damaged while queued: {while_queued}"
                );
            }
            let run = execute_once(&job, &job.open(), &Plan::default());
            assert_eq!(run.ranges, ranges, "{name}");
            assert_eq!(run.sum, Some(expected(8)), "{name}");
        }
    }
}

/// Only a checkpoint saved for what the job renders from is gone on from and published. One of
/// the same size and sample count saved for another yaw is discarded and every sample is traced
/// again. Fails when the reader does not compare the identity: the other sum is then resumed at
/// sample 3 and published.
#[test]
fn only_a_checkpoint_of_the_jobs_own_inputs_is_resumed_and_published() {
    for own in [true, false] {
        let (job, store) = Job::new(&format!("ckpt-inputs-{own}"), 8);
        let stop = AtomicBool::new(false);
        store.claim_next(&stop, Duration::from_millis(5)).unwrap();
        let mut rendered = store.load_job(&job.id).unwrap().0;
        let kept = if own {
            expected(3)
        } else {
            rendered.scene.yaw += 0.01;
            vec![Vec3::splat(1000.0); usize::from(PIXELS)]
        };
        let inputs = RenderIdentity::of(&rendered).unwrap();
        store
            .save_checkpoint(&job.id, &inputs, (16, 16), 3, &kept)
            .unwrap();
        drop(store);

        let again = job.open();
        let (saved, note, ranges) = if own {
            (3, RESUME_NOTE, vec![(3, 5)])
        } else {
            (0, DISCARDED_NOTE, vec![(0, 8)])
        };
        let info = job.status(&again);
        assert_eq!((info.samples_done, info.note.as_str()), (saved, note), "{own}");
        let run = execute_once(&job, &again, &Plan::default());
        assert_eq!(run.ranges, ranges, "{own}");
        assert_eq!(run.sum, Some(expected(8)), "{own}");
        assert_eq!(job.status(&again).phase, JobPhase::Done, "{own}");
    }
}

/// The periodic save at sample 512 fails and the stop comes before the ninth
/// slice. The stop writes the same sum again, and the restart goes on from 512. Fails when the
/// failed save clears the unsaved state (no second save, restart at 0).
#[test]
fn a_failed_periodic_save_is_written_again_at_the_stop() {
    let (job, store) = Job::new("save-retried", 576);
    let plan = Plan {
        stop_at: Some(512),
        failing_saves: 1,
        ..Plan::default()
    };
    let run = execute_once(&job, &store, &plan);
    assert_eq!(run.saves, [512, 512]);
    let info = job.status(&store);
    assert_eq!((info.samples_done, info.note.as_str()), (512, ""));
    drop(store);
    let again = job.open();
    assert_eq!(job.status(&again).samples_done, 512);
    let run = execute_once(&job, &again, &Plan::default());
    assert_eq!(run.ranges, [(512, 64)]);
    assert_eq!(run.sum, Some(expected(576)));
}

/// The control of the retry: a periodic save that succeeded is not written again at the stop.
#[test]
fn a_successful_periodic_save_is_not_repeated_at_the_stop() {
    let (job, store) = Job::new("save-once", 576);
    let plan = Plan {
        stop_at: Some(512),
        ..Plan::default()
    };
    let run = execute_once(&job, &store, &plan);
    assert_eq!(run.saves, [512]);
    let info = job.status(&store);
    assert_eq!((info.samples_done, info.note.as_str()), (512, ""));
}

/// With a good checkpoint of 64 samples, both the periodic and the stop save
/// fail. The job says so, claims 64, keeps the old bytes and goes on from 64. Fails when the
/// error is swallowed or the waiting job claims the traced 576.
#[test]
fn two_failed_saves_keep_the_previous_checkpoint_and_claim_no_more_than_it_holds() {
    let (job, store) = Job::new("save-lost", 640);
    job.save(&store, 64);
    let previous = std::fs::read(job.file()).unwrap();
    let plan = Plan {
        stop_at: Some(576),
        failing_saves: 2,
        ..Plan::default()
    };
    let run = execute_once(&job, &store, &plan);
    assert_eq!(run.saves, [576, 576]);
    let info = job.status(&store);
    assert_eq!(
        (info.samples_done, info.note.as_str()),
        (64, SAVE_FAILED_NOTE)
    );
    assert_eq!(std::fs::read(job.file()).unwrap(), previous);
    drop(store);
    let again = job.open();
    let info = job.status(&again);
    assert_eq!((info.samples_done, info.note.as_str()), (64, RESUME_NOTE));
    let run = execute_once(&job, &again, &Plan::default());
    assert_eq!(run.ranges.first(), Some(&(64, 64)));
    assert_eq!(run.sum, Some(expected(640)));
}

/// A save that fails after its file is in place is not counted by the running
/// server; the restart reads the file and goes on from what it really holds.
#[test]
fn a_save_that_failed_after_writing_is_counted_only_once_it_is_read_back() {
    let (job, store) = Job::new("save-unsynced", 576);
    let plan = Plan {
        stop_at: Some(512),
        failing_saves: 2,
        written_anyway: true,
        ..Plan::default()
    };
    execute_once(&job, &store, &plan);
    let info = job.status(&store);
    assert_eq!(
        (info.samples_done, info.note.as_str()),
        (0, SAVE_FAILED_NOTE)
    );
    drop(store);
    let again = job.open();
    assert_eq!(job.status(&again).samples_done, 512);
    let run = execute_once(&job, &again, &Plan::default());
    assert_eq!(run.ranges, [(512, 64)]);
    assert_eq!(run.sum, Some(expected(576)));
}

/// The store's own checkpoints report a real write failure (a folder stands
/// where the file goes). Fails when `StoreCheckpoints::save` logs the error and reports nothing.
#[test]
fn a_real_write_failure_reaches_the_waiting_job() {
    let (job, store) = Job::new("save-blocked", 576);
    let plan = Plan {
        stop_at: Some(512),
        block_at: Some(64),
        ..Plan::default()
    };
    let run = execute_once(&job, &store, &plan);
    assert_eq!(run.saves, [512, 512]);
    let info = job.status(&store);
    assert_eq!(
        (info.phase, info.samples_done, info.note.as_str()),
        (JobPhase::Queued, 0, SAVE_FAILED_NOTE)
    );
}

/// A stop ends the render after the slice in hand; the job waits in memory
/// while its state file still says it runs, which recovery turns into a resume. Fails when the
/// loop goes on after the stop or the interruption rewrites the state.
#[test]
fn a_stop_ends_the_render_after_its_slice_and_leaves_the_job_running_on_disk() {
    let (job, store) = Job::new("stop-at-once", 576);
    let plan = Plan {
        stop_at: Some(64),
        ..Plan::default()
    };
    let run = execute_once(&job, &store, &plan);
    assert_eq!(run.ranges, [(0, 64)]);
    let info = job.status(&store);
    assert_eq!((info.phase, info.samples_done), (JobPhase::Queued, 64));
    let path = job.dir.join(format!("{}.state.json", job_id_hex(&job.id)));
    let state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(state["state"], "running");
}

/// A job resumed after a restart still names the pixels that lost light
/// before it, beside those lost after it. Fails when the checkpoint does not carry the lost
/// pixels across the restart (the second run then names pixel 1 alone). Control: a job that
/// lost nothing writes no such field.
#[test]
fn a_resumed_job_names_the_pixels_lost_before_the_restart() {
    let (job, store) = Job::new("losses-resumed", 128);
    let plan = Plan {
        stop_at: Some(64),
        lossy_slices: vec![0],
        ..Plan::default()
    };
    let first = execute_once(&job, &store, &plan);
    assert_eq!(first.ranges, [(0, 64)]);
    assert_eq!(first.lost, BTreeSet::from([0]));
    drop(store);

    let reopened = job.open();
    let plan = Plan {
        lossy_slices: vec![64],
        ..Plan::default()
    };
    let second = execute_once(&job, &reopened, &plan);
    assert_eq!(second.ranges, [(64, 64)]);
    assert_eq!(second.lost, BTreeSet::from([0, 1]));

    let (clean, store) = Job::new("losses-none", 128);
    let plan = Plan {
        stop_at: Some(64),
        ..Plan::default()
    };
    assert_eq!(execute_once(&clean, &store, &plan).lost, BTreeSet::new());
    let path = clean
        .dir
        .join(format!("{}.state.json", job_id_hex(&clean.id)));
    let state = std::fs::read_to_string(path).unwrap();
    assert!(!state.contains("checkpoint_losses"), "{state}");
}

/// The executor saves the sum with its count every few slices and again at
/// the stop, each time as a new file. Fails when a save is left out or writes into the old
/// file (the second name of the first checkpoint then changes).
#[test]
fn the_executor_saves_every_few_slices_and_at_the_stop_without_writing_in_place() {
    let (job, store) = Job::new("saves-replace", 1088);
    job.save(&store, 64);
    let previous = std::fs::read(job.file()).unwrap();
    let kept = job.dir.join("first-checkpoint");
    std::fs::hard_link(job.file(), &kept).unwrap();
    let plan = Plan {
        stop_at: Some(640),
        ..Plan::default()
    };
    let run = execute_once(&job, &store, &plan);
    assert_eq!(run.saves, [576, 640]);
    assert_eq!(std::fs::read(&kept).unwrap(), previous);
    assert_eq!(job.status(&store).samples_done, 640);
}

/// A checkpoint the render cannot read is not rendered over: nothing is
/// traced, the job waits behind the others and says why.
#[test]
fn a_job_whose_checkpoint_cannot_be_read_waits_behind_the_others() {
    let (job, store) = Job::new("load-blocked", 8);
    let request = JobSubmit {
        client_token: [2; 16],
        label: "Next".to_owned(),
        scene: scene(16, 16),
        samples: 8,
        color_space: WireColorSpace::Srgb,
    };
    let next = store.submit("alice", &request, unix_now()).unwrap().job_id;
    std::fs::create_dir(job.file()).unwrap();
    // The blocked job was submitted first, so it is the one the executor takes.
    let run = execute_once(&job, &store, &Plan::default());
    assert_eq!(run.ranges, []);
    assert_eq!(run.saves, [] as [u32; 0]);
    let info = job.status(&store);
    assert_eq!(
        (info.phase, info.note.as_str()),
        (JobPhase::Queued, UNREADABLE_NOTE)
    );
    assert!(job.file().is_dir());
    let stop = AtomicBool::new(false);
    assert_eq!(
        store
            .claim_next(&stop, Duration::from_millis(5))
            .unwrap()
            .id,
        next
    );
}
