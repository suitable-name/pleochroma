//! The stability watch of the Solid view's picture, over scripted reads.

use crate::harness_support::verdicts::PictureWatch;
use std::time::Duration;

/// Reads `(milliseconds, hash)` in turn and returns the time of the first settled read.
fn settled_at(watch: &mut PictureWatch, reads: &[(u64, Option<u64>)]) -> Option<u64> {
    reads
        .iter()
        .find(|(at, picture)| watch.observe(*picture, Duration::from_millis(*at)))
        .map(|(at, _)| *at)
}

fn every_100_ms(from: u64, to: u64, picture: Option<u64>) -> Vec<(u64, Option<u64>)> {
    (from..=to).step_by(100).map(|at| (at, picture)).collect()
}

/// A picture that is missing never settles (a wait must not read it as the value
/// zero, and four zeros were "stable"); a hash of zero is an ordinary picture.
#[test]
fn a_missing_picture_never_settles_and_zero_is_a_picture() {
    let mut watch = PictureWatch::new(7);
    assert_eq!(settled_at(&mut watch, &every_100_ms(0, 8000, None)), None);
    assert!(watch.failure().contains("missing"));
    let mut zero = PictureWatch::new(7);
    assert_eq!(
        settled_at(&mut zero, &every_100_ms(0, 1000, Some(0))),
        Some(300)
    );
}

/// A gap ends the dwell, also of the picture seen before it; a changed
/// picture B needs its own whole dwell.
#[test]
fn a_gap_or_a_change_restarts_the_whole_dwell() {
    let mut reads = every_100_ms(0, 200, Some(1));
    reads.push((250, None));
    reads.extend(every_100_ms(300, 1000, Some(1)));
    assert_eq!(settled_at(&mut PictureWatch::new(7), &reads), Some(600));

    let mut changed = every_100_ms(0, 200, Some(1));
    changed.extend(every_100_ms(300, 1000, Some(2)));
    assert_eq!(settled_at(&mut PictureWatch::new(7), &changed), Some(600));

    let mut vanished = every_100_ms(0, 200, Some(1));
    vanished.extend(every_100_ms(300, 8000, None));
    let mut watch = PictureWatch::new(7);
    assert_eq!(settled_at(&mut watch, &vanished), None);
    assert!(watch.failure().contains("missing"));
}

/// The picture from before the action never settles, and one that changes on
/// every read times out.
#[test]
fn an_unchanged_or_restless_picture_times_out() {
    let mut unchanged = PictureWatch::new(7);
    assert_eq!(
        settled_at(&mut unchanged, &every_100_ms(0, 8000, Some(7))),
        None
    );
    assert!(unchanged.failure().contains("did not change"));
    let restless: Vec<_> = (0..80).map(|n| (n * 100, Some(100 + n))).collect();
    let mut watch = PictureWatch::new(7);
    assert_eq!(settled_at(&mut watch, &restless), None);
    assert!(watch.failure().contains("never stopped changing"));
}
