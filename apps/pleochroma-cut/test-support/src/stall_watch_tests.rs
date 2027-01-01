//! Unit tests of [`crate::stall_watch`], in invented time.

use std::{cell::Cell, time::Duration};

use crate::stall_watch::{Look, StallWatch};

const fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

const fn millis(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

#[test]
fn slow_work_is_waited_for_and_standing_work_is_not() {
    let mut watch = StallWatch::new(millis(1500), secs(120));
    for turn in 0..=10_u64 {
        let mark = (turn + 1).to_string();
        assert_eq!(watch.look(secs(turn * 100), false, &mark), Look::Wait);
    }
    assert_eq!(watch.look(secs(1119), false, "11"), Look::Wait);
    assert_eq!(watch.look(secs(1120), false, "11"), Look::Stalled);

    let mut watch = StallWatch::new(millis(1500), secs(120));
    let looks = [
        (millis(0), false),
        (millis(10_000), true),
        (millis(11_000), false),
        (millis(12_000), true),
        (millis(13_400), true),
    ];
    for (now, done) in looks {
        assert_eq!(watch.look(now, done, "a"), Look::Wait, "at {now:?}");
    }
    assert_eq!(watch.look(millis(13_500), true, "a"), Look::Done);

    let mut watch = StallWatch::new(secs(5), secs(1));
    assert_eq!(watch.look(secs(0), true, "x"), Look::Wait);
    assert_eq!(watch.look(secs(3), true, "x"), Look::Wait);
    assert_eq!(watch.look(secs(5), true, "x"), Look::Done);
}

/// Runs a watch of 1.5 s hold and 120 s patience in invented seconds; returns the result and the
/// number of steps.
fn run_in_seconds(longest: u64, read: impl Fn(u64) -> (bool, String)) -> (Result<(), String>, u64) {
    let now = Cell::new(0_u64);
    let steps = Cell::new(0_u64);
    let ended = StallWatch::new(millis(1500), secs(120)).run(
        "the live render",
        secs(longest),
        &mut || secs(now.get()),
        &mut || {
            now.set(now.get() + 1);
            steps.set(steps.get() + 1);
        },
        &mut || read(now.get()),
    );
    (ended, steps.get())
}

#[test]
fn the_wait_ends_with_the_reason_and_the_last_mark() {
    let (ended, steps) = run_in_seconds(3600, |t| (t >= 10, t.to_string()));
    assert_eq!((ended, steps), (Ok(()), 12));
    let (ended, _) = run_in_seconds(3600, |_| (false, "59 of 1024".to_owned()));
    assert_eq!(
        ended,
        Err(
            "the live render: not finished; nothing moved for 120 s (last: 59 of 1024)".to_owned()
        )
    );
    let (ended, _) = run_in_seconds(300, |t| (false, t.to_string()));
    assert_eq!(
        ended,
        Err("the live render: not finished after 300 s (last: 300)".to_owned())
    );
}
