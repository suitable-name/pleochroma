//! Test-only observation of the work a body color does, recorded by the callees that do it:
//! the Beer-Lambert exponential (`optics::absorption::body_transmittance`), the band sum of
//! one wavelength and the illuminant tabulation. A second evaluation anywhere in the call
//! chain is therefore counted, whoever makes it.
//!
//! The counts are per thread and read as the difference around one call ([`measure`]), so
//! tests running in parallel do not see each other. Not compiled outside tests.

use std::cell::Cell;

/// One expensive step of a body color.
#[derive(Debug, Clone, Copy)]
pub enum Work {
    /// An absorption spectrum evaluated at one wavelength.
    BandSum,
    /// One Beer-Lambert evaluation.
    Exponential,
    /// One tabulation of the illuminant times the observer.
    IlluminantWeights,
}

/// How often each step ran.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub(crate) band_sums: usize,
    pub(crate) exponentials: usize,
    pub(crate) illuminant_weights: usize,
}

thread_local! {
    static COUNTS: Cell<Counts> = const {
        Cell::new(Counts {
            band_sums: 0,
            exponentials: 0,
            illuminant_weights: 0,
        })
    };
}

/// Records one step on this thread.
pub fn record(step: Work) {
    COUNTS.with(|cell| {
        let mut counts = cell.get();
        match step {
            Work::BandSum => counts.band_sums += 1,
            Work::Exponential => counts.exponentials += 1,
            Work::IlluminantWeights => counts.illuminant_weights += 1,
        }
        cell.set(counts);
    });
}

/// `run`'s result and the steps it made on this thread.
pub fn measure<T>(run: impl FnOnce() -> T) -> (T, Counts) {
    let before = COUNTS.with(Cell::get);
    let result = run();
    let after = COUNTS.with(Cell::get);
    let counts = Counts {
        band_sums: after.band_sums - before.band_sums,
        exponentials: after.exponentials - before.exponentials,
        illuminant_weights: after.illuminant_weights - before.illuminant_weights,
    };
    (result, counts)
}
