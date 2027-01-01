//! The display denoiser abandons a superseded denoise. The denoiser has no thread
//! here (the test holds the other ends of both channels), so what it does with the jobs and the
//! pictures is exact.

use super::{
    tests::{SIZE, sum},
    *,
};

/// A denoiser without a thread: the test holds the other ends of both channels.
fn threadless() -> (
    DisplayDenoiser,
    mpsc::Receiver<Job>,
    mpsc::Sender<DisplayPicture>,
) {
    let (jobs, job_rx) = mpsc::channel();
    let (picture_tx, pictures) = mpsc::channel();
    let denoiser = DisplayDenoiser {
        jobs,
        pictures,
        cancel: Arc::new(AtomicBool::new(false)),
        in_flight: false,
        dirty: false,
        gone: false,
        spare_sum: None,
        generation: 0,
        abandon: Arc::new(AtomicBool::new(false)),
    };
    (denoiser, job_rx, picture_tx)
}

fn picture(generation: u64, samples: u32, marker: u8) -> DisplayPicture {
    DisplayPicture {
        generation,
        samples,
        rgba: vec![marker; 4],
        sum: Vec::new(),
    }
}

/// The final picture does not wait for a denoise of an older sum. The superseded job
/// is told to stop, and a picture the thread still sends for it is dropped, not taken for the
/// final one.
#[test]
fn the_final_picture_abandons_a_superseded_denoise() {
    let (mut denoiser, job_rx, picture_tx) = threadless();
    let total = vec![Vec3::ONE; 4];
    assert!(matches!(
        denoiser.tick(true, 2, &total),
        DisplayUpdate::Nothing
    ));
    let first = job_rx.try_recv().expect("the tick submitted a job");
    assert_eq!(first.generation, 1);
    assert!(!first.abandon.load(Ordering::Relaxed));

    // The thread answers the old job late, then the final one (generation 3: the
    // abandonment is generation 2).
    picture_tx.send(picture(1, 2, 1)).unwrap();
    picture_tx.send(picture(3, 6, 3)).unwrap();
    let rgba = denoiser
        .finish(6, &total, Duration::from_secs(300), || {
            Err("the final picture waited for a heartbeat")
        })
        .expect("the final picture arrives")
        .expect("the thread is alive");

    assert!(
        first.abandon.load(Ordering::Relaxed),
        "the superseded denoise is told to stop"
    );
    assert_eq!(rgba, vec![3; 4], "the final picture is the final job's");
    let last = job_rx.try_recv().expect("the final sum was submitted");
    assert_eq!(last.generation, 3);
    assert_eq!(last.samples, 6);
}

/// A tick never shows the picture of an abandoned job.
#[test]
fn a_picture_of_an_abandoned_job_is_never_shown() {
    let (mut denoiser, _job_rx, picture_tx) = threadless();
    let total = vec![Vec3::ONE; 4];
    denoiser.tick(true, 2, &total);
    denoiser.abandon_in_flight();
    picture_tx.send(picture(1, 2, 1)).unwrap();
    assert!(matches!(
        denoiser.tick(false, 2, &total),
        DisplayUpdate::Nothing
    ));
    assert!(!denoiser.in_flight);
    assert!(denoiser.spare_sum.is_some(), "its buffer is still reused");
}

/// A job whose abandon flag is already up is skipped, and the thread goes
/// on to the next job instead of ending.
#[test]
fn the_thread_skips_an_abandoned_job_and_serves_the_next() {
    let scene = crate::test_support::scene(SIZE.0, SIZE.1);
    let len = (scene.width * scene.height) as usize;
    let inputs = GuideInputs::of(&posed_scene(&scene));
    let (jobs, job_rx) = mpsc::channel();
    let (picture_tx, pictures) = mpsc::channel();
    let job = |generation: u64, abandoned: bool| Job {
        generation,
        abandon: Arc::new(AtomicBool::new(abandoned)),
        samples: 2,
        sum: sum(len, 1.0),
    };
    jobs.send(job(1, true)).unwrap();
    jobs.send(job(2, false)).unwrap();
    drop(jobs);

    // Returns once the job channel is drained and closed.
    run(&inputs, &AtomicBool::new(false), &job_rx, &picture_tx);
    drop(picture_tx);

    let generations: Vec<u64> = pictures.iter().map(|p| p.generation).collect();
    assert_eq!(generations, vec![2]);
}
