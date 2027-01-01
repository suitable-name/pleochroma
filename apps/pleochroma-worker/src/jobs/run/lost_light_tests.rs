//! A durable job's lost light from the tracer to the list the clients get, across a
//! restart.

use super::*;
use crate::{
    jobs::Limits,
    test_support::{TempDir, zircon_scene},
};
use pleochroma::{optics::raytracer::InjectedFieldSolveFailure, renderer::gpu_backend::GpuBackend};
use pleochroma_net::messages::{JobInfo, JobSubmit, WireColorSpace};
use std::{cell::Cell, sync::Arc};

/// Runs the executor with the real renderer until the claimed job ends, or, with `stop_at`,
/// until that many samples are traced.
fn execute(store: &JobStore, stop_at: Option<u32>) {
    let lane = RenderLane {
        prefer_gpu: false,
        gpu: Arc::new(GpuBackend::disabled()),
        threads: 2,
    };
    let stop = AtomicBool::new(false);
    let notices = Cell::new(0_u32);
    let on_change = |_: &JobId| {
        notices.set(notices.get() + 1);
        // The second notice is the end of the job.
        if notices.get() == 2 {
            stop.store(true, Ordering::Release);
        }
    };
    run_with(store, &stop, &on_change, &|| true, &|_, job, hooks| {
        let progress = |done| {
            (hooks.progress)(done);
            if stop_at == Some(done) {
                hooks.stop.store(true, Ordering::Release);
            }
        };
        let stopping = Hooks {
            cancel: hooks.cancel,
            stop: hooks.stop,
            progress: &progress,
            checkpoints: hooks.checkpoints,
            save_every: hooks.save_every,
        };
        render_job(job, &lane, None, &stopping)
    });
}

/// The listed row of a 128-sample job whose first 64 samples are traced with channel
/// `failing`, and whose rest is traced soundly after a restart.
fn listed_after_a_resume(name: &str, failing: Option<usize>) -> JobInfo {
    let dir = TempDir::new(name);
    let open = || JobStore::open(dir.path(), Limits::default(), unix_now()).unwrap();
    let store = open();
    let request = JobSubmit {
        client_token: [1; 16],
        label: "Lossy".to_owned(),
        scene: zircon_scene(16, 16),
        samples: 128,
        color_space: WireColorSpace::Srgb,
    };
    store.submit("alice", &request, unix_now()).unwrap();
    {
        let _injected = InjectedFieldSolveFailure::inherit(failing);
        execute(&store, Some(64));
    }
    let half = store.list("alice").remove(0);
    assert_eq!(half.samples_done, 64, "stopped with half the job saved");
    drop(store);
    let store = open();
    execute(&store, None);
    store.list("alice").remove(0)
}

/// Fails when the losses of a job's first run are not saved with its checkpoint, or are
/// not in the note the list shows once the job is done.
#[test]
fn a_resumed_jobs_list_row_tells_what_was_lost_before_the_restart() {
    let clean = listed_after_a_resume("lost-job-clean", None);
    assert_eq!((clean.samples_done, clean.note.as_str()), (128, ""));
    let lossy = listed_after_a_resume("lost-job", Some(3));
    assert_eq!(lossy.samples_done, 128);
    assert!(
        lossy
            .note
            .ends_with("pixel(s) are missing light because a crystal boundary solve failed."),
        "{}",
        lossy.note
    );
    assert!(!lossy.note.starts_with("0 "), "{}", lossy.note);
}
