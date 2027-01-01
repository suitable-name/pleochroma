//! Which generations are the same stone.
//!
//! A solve and a frame name their design by a generation that was fixed when they started. An
//! edit that changes nothing a solve reads (the RI range choice) moves the generation without
//! moving the stone. The number in flight is left alone: where it meets the live design, it is
//! translated with [`generation_now`].

use super::runtime::RUNTIME;

/// The newest run of generations that are the same in one respect: in everything a solve and its
/// panel read, or in the masts alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct SameStone {
    first: u64,
    last: u64,
}

impl SameStone {
    /// The edit that moved `from` to `to` changed nothing a solve reads.
    pub(super) const fn carry(&mut self, from: u64, to: u64) {
        if self.last != from {
            self.first = from;
        }
        self.last = to;
    }

    /// `generation`, or the newest one of the run it belongs to.
    #[must_use]
    pub(super) const fn now(self, generation: u64) -> u64 {
        if generation >= self.first && generation < self.last {
            self.last
        } else {
            generation
        }
    }
}

/// Records that the edit which moved the open design from `from` to `to` left the stone as it is.
/// What is the same stone has the same masts.
pub(in crate::gui::editor) fn carry_over(from: u64, to: u64) {
    RUNTIME.with_mut(|rt| {
        rt.of_design.same_stone.carry(from, to);
        rt.of_design.same_masts.carry(from, to);
    });
}

/// Records that the edit which moved the open design from `from` to `to` left its masts as they
/// are, while the look of the panel may have changed.
pub(in crate::gui::editor) fn carry_masts(from: u64, to: u64) {
    RUNTIME.with_mut(|rt| rt.of_design.same_masts.carry(from, to));
}

/// The number the live design has for the masts of `generation`.
#[must_use]
pub(super) fn masts_now(generation: u64) -> u64 {
    RUNTIME.with(|rt| rt.of_design.same_masts.now(generation))
}

/// The number the live design has for the stone of `generation`.
#[must_use]
pub(in crate::gui::editor) fn generation_now(generation: u64) -> u64 {
    RUNTIME.with(|rt| rt.of_design.same_stone.now(generation))
}

#[cfg(test)]
mod tests {
    use super::{SameStone, carry_masts, carry_over, generation_now, masts_now};

    /// A range choice keeps the stone and the masts, a change of the look the masts alone, a
    /// tier edit neither.
    #[test]
    fn a_change_of_the_look_carries_the_masts_and_not_the_stone() {
        let seen = || (generation_now(5), masts_now(5), masts_now(4));
        carry_over(5, 6);
        assert_eq!(seen(), (6, 6, 4));
        carry_masts(6, 7);
        assert_eq!(seen(), (6, 7, 4));
        carry_over(7, 8);
        assert_eq!(generation_now(5), 5);
        assert_eq!(generation_now(7), 8);
        assert_eq!(masts_now(5), 8);
        // Nothing is carried for a tier edit.
        assert_eq!((masts_now(9), masts_now(5)), (9, 8));
    }

    #[test]
    fn a_run_of_equal_stones_names_its_newest_generation() {
        assert_eq!(SameStone::default().now(4), 4, "no run");

        let mut same = SameStone::default();
        same.carry(5, 6);
        same.carry(6, 7);
        let seen: Vec<u64> = [4, 5, 6, 7, 8].map(|generation| same.now(generation)).into();
        assert_eq!(seen, [4, 7, 7, 7, 8]);

        same.carry(9, 10);
        assert_eq!([same.now(5), same.now(9), same.now(10)], [5, 10, 10]);
        // The reserved numbers of the Slice tool's frames lie in no run.
        assert_eq!(same.now(u64::MAX), u64::MAX);
    }
}
