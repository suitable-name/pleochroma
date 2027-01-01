//! The trial sequences of the bracket search behind [`super::bisect_tier_mast`], pinned with
//! synthetic figures: the order and the values of every trial are what "the same search"
//! means, so a split of the function that moves one floating-point operation shows here.

use super::{Expansion, Measure, bisect_bracket, expand_to_bracket};
use crate::design::TargetResolveError;
use std::cell::RefCell;

/// A [`Measure`] over `figure` that records every mast it is asked about.
fn recording<'a>(
    trials: &'a RefCell<Vec<f64>>,
    figure: impl Fn(f64) -> Option<f64> + 'a,
) -> Box<Measure<'a>> {
    Box::new(
        move |mast: f64| -> Result<Option<f64>, TargetResolveError> {
            trials.borrow_mut().push(mast);
            Ok(figure(mast))
        },
    )
}

/// `bisect_tier_mast`: a search from a seed doubles the mast, one trial per step. The
/// figure `8 / mast` against the target 1.5 from the anchor 1.0 is above the target at 2 and 4,
/// and below it at 8, where the bracket is found.
#[test]
fn a_seed_search_tries_these_masts_in_this_order() {
    let trials = RefCell::new(Vec::new());
    let measure = recording(&trials, |mast| Some(8.0 / mast));
    let found = expand_to_bracket(&*measure, 1.0, 6.5, true, 2.0, 1e-3, 1.5)
        .expect("the synthetic figure measures");
    assert_eq!(
        found,
        Expansion::Bracket {
            mast: 8.0,
            diff: 1.0 - 1.5
        }
    );
    assert_eq!(*trials.borrow(), [2.0, 4.0, 8.0]);
}

/// `bisect_tier_mast`: the bisection of a bracket tries the midpoints in order and ends
/// within the aim. The figure `mast` against the target 1.5 between 0 and 8: 4, 2, 1, then 1.5
/// itself.
#[test]
fn a_bisection_tries_these_midpoints_in_this_order() {
    let trials = RefCell::new(Vec::new());
    let measure = recording(&trials, Some);
    let mast = bisect_bracket(&*measure, 0.0, 8.0, 1e-3, 1.5, 0).expect("the figure measures");
    assert_eq!(*trials.borrow(), [4.0, 2.0, 1.0, 1.5]);
    assert_eq!(mast.to_bits(), 1.5_f64.to_bits());
}

/// `bisect_tier_mast`: a search that revisits starts with the slope's own small ratio,
/// 1.002 here, and squares the ratio each further step up to the doubling of a seed search.
#[test]
fn a_revisit_search_tries_these_masts_in_this_order() {
    let trials = RefCell::new(Vec::new());
    let measure = recording(&trials, |mast| Some(8.0 / mast));
    let found = expand_to_bracket(&*measure, 1.0, 6.5, true, 1.002, 1e-9, 1.5)
        .expect("the synthetic figure measures");
    let trials = trials.borrow();
    let last = trials[trials.len() - 1];
    assert!(matches!(found, Expansion::Bracket { mast, .. } if mast.to_bits() == last.to_bits()));
    assert_eq!(trials[0].to_bits(), 1.002_f64.to_bits());
    assert_eq!(trials[1].to_bits(), (1.002 * (1.002 * 1.002_f64)).to_bits());
    let ratios: Vec<f64> = std::iter::once(1.0)
        .chain(trials.iter().copied())
        .collect::<Vec<_>>()
        .windows(2)
        .map(|pair| pair[1] / pair[0])
        .collect();
    assert!(
        ratios.windows(2).all(|pair| pair[1] >= pair[0]),
        "the ratio only grows: {ratios:?}"
    );
    assert!(
        ratios.iter().all(|ratio| *ratio <= 2.0 + 1e-12),
        "the ratio is capped at 2: {ratios:?}"
    );
    assert_eq!(
        (trials[trials.len() - 1] / trials[trials.len() - 2]).to_bits(),
        2.0_f64.to_bits()
    );
}

/// `bisect_tier_mast`: a trial that does not measure is walked back by the midpoint
/// toward the last good mast, at most six times, and then the expansion reports it did not
/// reach. The figure measures up to 3: the trial at 4 is walked back to 3, the trial at 6 is
/// walked back six times (4.5, 3.75, ...) without a measure.
#[test]
fn an_unmeasurable_trial_is_walked_back_at_most_six_times() {
    let trials = RefCell::new(Vec::new());
    let measure = recording(&trials, |mast| (mast <= 3.0).then_some(8.0 / mast));
    let found = expand_to_bracket(&*measure, 1.0, 6.5, true, 2.0, 1e-3, 1.5)
        .expect("a trial that does not measure is not an error");
    assert_eq!(found, Expansion::Unreached);
    assert_eq!(
        *trials.borrow(),
        [
            2.0, 4.0, 3.0, 6.0, 4.5, 3.75, 3.375, 3.1875, 3.09375, 3.046_875
        ]
    );
}
