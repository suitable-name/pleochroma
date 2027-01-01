use super::{FigureJob, FigureLoader, Pixels, run_job};
use crate::gui::help::figures;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

const WAIT: Duration = Duration::from_secs(10);

/// A job over the first embedded pictures; `None` when this build embeds none.
fn job(generation: u64) -> Option<FigureJob> {
    let names = figures::embedded_names();
    if names.is_empty() {
        return None;
    }
    Some(FigureJob {
        chapter: 7,
        generation,
        names,
    })
}

/// The worker delivers every requested picture with the chapter and
/// request number it was asked under.
#[test]
fn a_current_job_delivers_each_picture_in_order() {
    let Some(job) = job(3) else { return };
    // The delivery callback is `'static`, so it owns a handle to the log.
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    let count = job.names.len();
    run_job(
        &job,
        || false,
        &figures::decode_named,
        &move |chapter, generation, name, pixels| {
            assert!(pixels.is_some(), "{name} decodes");
            sink.lock().expect("seen").push((chapter, generation));
        },
    );
    let seen = log.lock().expect("seen").clone();
    assert_eq!(seen.len(), count);
    assert!(
        seen.iter()
            .all(|&(chapter, generation)| chapter == 7 && generation == 3)
    );
}

/// A late job cannot replace a newer choice. Once a newer request
/// exists the older chapter's pictures are not decoded or delivered at all.
#[test]
fn an_abandoned_job_delivers_nothing() {
    let Some(job) = job(3) else { return };
    let delivered = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&delivered);
    run_job(&job, || true, &figures::decode_named, &move |_, _, _, _| {
        counter.fetch_add(1, Ordering::Relaxed);
    });
    assert_eq!(delivered.load(Ordering::Relaxed), 0);
}

#[test]
fn closing_help_stops_the_pictures_between_two() {
    // Closed from the start, closed by the first delivery, pictures that are delivered.
    for (closed_at_start, delivery_closes, pictures) in
        [(false, true, 1), (false, false, 3), (true, false, 0)]
    {
        let closed = Arc::new(AtomicBool::new(closed_at_start));
        let switch = Arc::clone(&closed);
        let decoded = AtomicUsize::new(0);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let job = FigureJob {
            chapter: 7,
            generation: 3,
            names: vec!["a", "b", "c"],
        };
        run_job(
            &job,
            || closed.load(Ordering::Acquire),
            &|_| {
                decoded.fetch_add(1, Ordering::Relaxed);
                None
            },
            &move |chapter, generation, name, _| {
                sink.lock().expect("seen").push((chapter, generation, name));
                if delivery_closes {
                    switch.store(true, Ordering::Release);
                }
            },
        );
        let expected = [(7, 3, "a"), (7, 3, "b"), (7, 3, "c")];
        assert_eq!(seen.lock().expect("seen").as_slice(), &expected[..pictures]);
        assert_eq!(decoded.load(Ordering::Relaxed), pictures);
    }
}

#[test]
fn dropping_the_loader_delivers_nothing_more() {
    let (post, answer) = mpsc::channel();
    let (decode_started, started) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let loader = FigureLoader::spawn_with(
        move |_, _, name, _| {
            let _ = post.send(name);
        },
        move |_| {
            let _ = decode_started.send(());
            gate.recv_timeout(WAIT).ok()?;
            Some(Pixels::new(1, 1))
        },
    );
    loader.request(7, vec!["a", "b"]);
    assert_eq!(started.recv_timeout(WAIT), Ok(()));
    drop(loader);
    release.send(()).expect("release the running decode");
    // The channel closes when the worker's thread has ended.
    assert_eq!(
        answer.recv_timeout(WAIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
}

#[test]
fn an_empty_chapter_asks_for_no_worker() {
    let delivered = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&delivered);
    let loader = FigureLoader::spawn(move |_, _, _, _| {
        counter.fetch_add(1, Ordering::Relaxed);
    });
    let fault = crate::harness_support::refuse_next_thread("help-figures");
    let first = loader.request(1, vec![]);
    assert!(loader.is_current(first));
    let second = loader.request(2, vec![]);
    assert!(!loader.is_current(first));
    assert!(loader.is_current(second));
    // Still armed: no thread was asked for.
    assert!(fault.withdraw());
    assert_eq!(delivered.load(Ordering::Relaxed), 0);
}

#[test]
fn a_refused_thread_is_asked_for_again_by_the_next_request() {
    let (post, answer) = mpsc::channel();
    let loader = FigureLoader::spawn_with(
        move |chapter, generation, name, pixels| {
            let _ = post.send((chapter, generation, name, pixels.is_some()));
        },
        |_| Some(Pixels::new(1, 1)),
    );
    let fault = crate::harness_support::refuse_next_thread("help-figures");
    assert_eq!(loader.request(7, vec!["a", "b"]), 1);
    assert!(fault.reached());
    assert_eq!(answer.recv_timeout(WAIT), Ok((7, 1, "a", false)));
    assert_eq!(answer.recv_timeout(WAIT), Ok((7, 1, "b", false)));
    assert_eq!(answer.try_recv(), Err(mpsc::TryRecvError::Empty));
    assert_eq!(loader.request(7, vec!["a", "b"]), 2);
    assert_eq!(answer.recv_timeout(WAIT), Ok((7, 2, "a", true)));
    assert_eq!(answer.recv_timeout(WAIT), Ok((7, 2, "b", true)));
}

#[test]
fn a_panicking_decode_releases_the_remaining_captions() {
    let (post, answer) = mpsc::channel();
    let loader = FigureLoader::spawn_with(
        move |chapter, generation, name, pixels| {
            let _ = post.send((chapter, generation, name, pixels.is_some()));
        },
        |name| {
            assert_ne!(name, "b", "the second picture cannot decode");
            Some(Pixels::new(1, 1))
        },
    );
    assert_eq!(loader.request(7, vec!["a", "b", "c"]), 1);
    assert_eq!(answer.recv_timeout(WAIT), Ok((7, 1, "a", true)));
    assert_eq!(answer.recv_timeout(WAIT), Ok((7, 1, "b", false)));
    assert_eq!(answer.recv_timeout(WAIT), Ok((7, 1, "c", false)));
    assert_eq!(loader.request(7, vec![]), 2);
    assert!(loader.is_current(2));
    assert_eq!(loader.request(7, vec!["a"]), 3);
    assert_eq!(answer.recv_timeout(WAIT), Ok((7, 3, "a", true)));
}

#[test]
fn a_new_chapter_overtakes_a_picture_while_it_decodes() {
    let (post, answer) = mpsc::channel();
    let (decode_started, started) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let loader = FigureLoader::spawn_with(
        move |chapter, generation, name, pixels| {
            let _ = post.send((chapter, generation, name, pixels.is_some()));
        },
        move |name| {
            if name == "a" {
                let _ = decode_started.send(());
                gate.recv_timeout(WAIT).ok()?;
            }
            Some(Pixels::new(1, 1))
        },
    );
    loader.request(7, vec!["a", "b"]);
    assert_eq!(started.recv_timeout(WAIT), Ok(()));
    loader.request(8, vec!["c"]);
    release.send(()).expect("release the old decode");
    assert_eq!(answer.recv_timeout(WAIT), Ok((8, 2, "c", true)));
    assert_eq!(answer.try_recv(), Err(mpsc::TryRecvError::Empty));
}
