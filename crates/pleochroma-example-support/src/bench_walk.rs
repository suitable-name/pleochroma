//! The calls one case of the `tracer_cpu` bench makes, in a module the bench and
//! `tests/examples_and_benches_facts.rs` both use, so the test runs the sequence that is timed.

use pleochroma::optics::raytracer::Estimator;

/// Every 120th pixel of the frame: 1 000 pixels of 400 x 300.
pub const STRIDE: u32 = 120;

/// The arguments of one `trace_pixels_interleaved` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameCall {
    /// The first traced pixel.
    pub first_pixel: u32,
    /// The distance between traced pixels.
    pub stride: u32,
    /// The index of the first sample of every traced pixel.
    pub sample_index: u32,
    /// The samples per traced pixel.
    pub samples: u32,
}

/// The untimed call that checks the workload's output before anything is measured.
pub const WARM_UP: FrameCall = FrameCall {
    first_pixel: 0,
    stride: STRIDE,
    sample_index: 0,
    samples: 1,
};

/// The call of timed iteration `iteration` (from 1): one pixel later and one sample index later
/// than the call before, so one replayed sequence cannot be learned.
#[must_use]
pub const fn timed_call(iteration: u32) -> FrameCall {
    FrameCall {
        first_pixel: iteration % STRIDE,
        stride: STRIDE,
        sample_index: iteration,
        samples: 1,
    }
}

/// Runs one bench case: selects `estimator`, traces the warm-up and hands its output to
/// `check`, then gives `bench` the closure it times.
pub fn run_case<O>(
    estimator: Estimator,
    select: impl FnOnce(Estimator),
    mut trace: impl FnMut(FrameCall) -> O,
    check: impl FnOnce(&O),
    bench: impl FnOnce(&mut dyn FnMut() -> O),
) {
    select(estimator);
    check(&trace(WARM_UP));
    let mut iteration = 0u32;
    bench(&mut || {
        iteration = iteration.wrapping_add(1);
        trace(timed_call(iteration))
    });
}
