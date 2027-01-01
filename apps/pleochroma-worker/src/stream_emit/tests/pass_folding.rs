//! How the tracer folds a finished pass into the sum it reports: a streamed pass hands its
//! own frame over, and every route into a synchronous sum clears non-finite pixels.

use crate::{
    blocks::lock::lock,
    render_core::Frame,
    stream_emit::tracer::{Reporter, SharedState, take_traced_range},
};
use glam::Vec3;
use std::sync::{Arc, Mutex, mpsc};

const PIXELS: usize = 4;
const NAN_PIXEL: Vec3 = Vec3::new(f32::NAN, 1.0, 1.0);

#[derive(Clone, Default)]
struct LogSink(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for LogSink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Everything `run` logs, as text.
fn log_of(run: impl FnOnce()) -> String {
    let sink = LogSink::default();
    let writer = sink.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    tracing::subscriber::with_default(subscriber, run);
    String::from_utf8(sink.0.lock().unwrap().clone()).unwrap()
}

fn fresh_target(frame: Frame<'_>) -> &mut [Vec3] {
    match frame {
        Frame::Fresh(target) => target,
        Frame::Prefix { .. } => panic!("a streamed pass starts a fresh frame"),
    }
}

/// A streamed pass (`local == None`) traces into its own frame and
/// the pending delta takes that very buffer when nothing is pending, with no copy through a
/// scratch frame; a delta that already holds samples sums the next pass, and a pass that
/// does not finish (cancel) folds nothing, so the completed prefix stays exact.
#[test]
fn a_streamed_pass_hands_the_pending_delta_its_own_frame() {
    let state = Arc::new(Mutex::new(SharedState::new(PIXELS)));
    let (progress_tx, _progress_rx) = mpsc::channel();
    let reporter = Reporter::new(&state, &progress_tx);
    let (mut pass, mut produced) = (Vec::new(), 0);

    let mut traced_into = None;
    assert!(
        reporter.single_pass((0, 1), &mut produced, &mut pass, PIXELS, |frame| {
            let target = fresh_target(frame);
            target.fill(Vec3::ONE);
            traced_into = Some(target.as_ptr());
            true
        })
    );
    let pending_at = lock(&state).pending_delta.buffer_ptr();
    assert_eq!(
        traced_into,
        Some(pending_at),
        "the delta holds the pass frame itself"
    );

    assert!(
        reporter.single_pass((1, 1), &mut produced, &mut pass, PIXELS, |frame| {
            let target = fresh_target(frame);
            assert!(
                target.iter().all(|pixel| *pixel == Vec3::ZERO),
                "a pass starts from zero"
            );
            target.fill(Vec3::splat(2.0));
            true
        })
    );

    // A cancelled pass leaves what was completed alone.
    assert!(
        !reporter.single_pass((2, 1), &mut produced, &mut pass, PIXELS, |frame| {
            fresh_target(frame).fill(Vec3::splat(100.0));
            false
        })
    );
    assert_eq!(produced, 2);
    let traced = take_traced_range(&state);
    assert_eq!(traced.done, 2);
    assert_eq!(traced.sum, vec![Vec3::splat(3.0); PIXELS]);
}

/// The synchronous `single_pass` clears a non-finite pixel in its
/// first (fresh) pass and in a later (prefix) pass, counts each, and logs the first only.
#[test]
fn a_synchronous_single_pass_clears_non_finite_pixels_in_every_pass() {
    let state = Arc::new(Mutex::new(SharedState::new(0)));
    let (progress_tx, _progress_rx) = mpsc::channel();
    let reporter = Reporter::synchronous(&state, &progress_tx);
    let (mut pass, mut produced) = (Vec::new(), 0);

    let log = log_of(|| {
        assert!(
            reporter.single_pass((0, 1), &mut produced, &mut pass, PIXELS, |frame| {
                let Frame::Fresh(target) = frame else {
                    panic!("the first pass starts a fresh frame")
                };
                target.fill(Vec3::ONE);
                target[1] = NAN_PIXEL;
                true
            })
        );
        assert!(
            reporter.single_pass((1, 1), &mut produced, &mut pass, PIXELS, |frame| {
                let Frame::Prefix { sum, filter } = frame else {
                    panic!("a later pass extends the prefix")
                };
                let mut contribution = vec![Vec3::ONE; PIXELS];
                contribution[2] = NAN_PIXEL;
                filter(&mut contribution);
                for (total, value) in sum.iter_mut().zip(&contribution) {
                    *total += *value;
                }
                true
            })
        );
    });

    assert_eq!(reporter.non_finite_pixels(), 2);
    assert_eq!(
        log.matches("non-finite channel").count(),
        1,
        "logged once per job: {log}"
    );
    reporter.finish_synchronous();
    let traced = take_traced_range(&state);
    assert_eq!(traced.done, 2);
    assert_eq!(
        traced.sum,
        vec![Vec3::splat(2.0), Vec3::ONE, Vec3::ONE, Vec3::splat(2.0)]
    );
}

/// A hybrid batch folded through `fold_owned` (adopted as the first
/// frame, summed into the prefix after that) is cleared of non-finite pixels too.
#[test]
fn a_synchronous_hybrid_fold_clears_non_finite_pixels() {
    let state = Arc::new(Mutex::new(SharedState::new(0)));
    let (progress_tx, _progress_rx) = mpsc::channel();
    let reporter = Reporter::synchronous(&state, &progress_tx);
    let mut produced = 0;

    let mut first = vec![Vec3::ONE; PIXELS];
    first[0] = NAN_PIXEL;
    reporter.fold_owned(0, 1, &mut first, &mut produced);
    let mut second = vec![Vec3::ONE; PIXELS];
    second[3] = NAN_PIXEL;
    reporter.fold_owned(1, 1, &mut second, &mut produced);

    assert_eq!(reporter.non_finite_pixels(), 2);
    assert_eq!(produced, 2);
    reporter.finish_synchronous();
    let traced = take_traced_range(&state);
    assert_eq!(
        traced.sum,
        vec![Vec3::ONE, Vec3::splat(2.0), Vec3::splat(2.0), Vec3::ONE]
    );
}
