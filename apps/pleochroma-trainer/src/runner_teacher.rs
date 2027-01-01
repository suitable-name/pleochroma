//! Which rollout samples get a finite-difference label.
//!
//! The simulator can say, at a state, how each score component moves per degree of every free
//! tier (`TeacherLabel`). A label costs one or two candidate evaluations per free tier plus the
//! oracle step, so only a share of the visited states is labelled: one in every `label_every`.
//! The choice is pure arithmetic on counters, so a run labels the same samples every time.

/// Advance a slot's phase by its own committed steps. Period zero disables labels.
pub(super) const fn advance_phase(every: usize, phase: usize, steps: usize) -> usize {
    if every == 0 {
        return 0;
    }
    let increment = steps % every;
    let remaining = every - phase;
    if increment >= remaining {
        increment - remaining
    } else {
        phase + increment
    }
}

/// Initial phase, or the deterministic starting phase migrated from an old scalar pass count.
pub(super) const fn slot_phase(every: usize, legacy_pass: usize, slot: usize) -> usize {
    if every == 0 {
        0
    } else {
        advance_phase(every, legacy_pass % every, slot)
    }
}

pub(super) const fn labels_at_phase(every: usize, phase: usize) -> bool {
    every != 0 && phase == 0
}

#[cfg(test)]
const fn labels_pass(every: usize, pass: usize, slot: usize) -> bool {
    labels_at_phase(every, slot_phase(every, pass, slot))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_period_of_zero_labels_nothing() {
        for slot in 0..8 {
            assert!(!labels_pass(0, 0, slot));
            assert!(!labels_pass(0, 17, slot));
        }
    }

    #[test]
    fn a_period_of_one_labels_everything() {
        for (pass, slot) in [(0, 0), (3, 2), (128, 15)] {
            assert!(labels_pass(1, pass, slot));
        }
    }

    #[test]
    fn a_pass_schedule_labels_every_slot_once_per_period_for_any_slot_count() {
        assert!(
            labels_pass(4, usize::MAX, 1),
            "a wrapped counter stays in range"
        );
        // 27 slots, period 2: the labelled half alternates from pass to pass.
        for pass in 0..4 {
            let flagged: Vec<usize> = (0..27).filter(|&w| labels_pass(2, pass, w)).collect();
            assert_eq!(flagged.len(), 14 - pass % 2, "pass {pass}");
            assert!(flagged.iter().all(|w| (w + pass).is_multiple_of(2)));
        }
        for every in 1..=5 {
            for slot in 0..12 {
                let labelled = (0..every * 6)
                    .filter(|&pass| labels_pass(every, pass, slot))
                    .count();
                assert_eq!(labelled, 6, "every {every} slot {slot}");
            }
        }
    }

    #[test]
    fn the_share_of_labelled_samples_is_one_in_period() {
        let every = 2;
        let (workers, passes) = (6, 40);
        let mut labelled = 0;
        for pass in 0..passes {
            for slot in 0..workers {
                labelled += usize::from(labels_pass(every, pass, slot));
            }
        }
        assert_eq!(labelled, workers * passes / every);
    }
}
