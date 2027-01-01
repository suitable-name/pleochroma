//! What became of each design of a library batch (tilt curves, RI ranges): the outcomes, their
//! counters and the summary line.

use super::{angle_table_summary, designs_text, lanes::not_reached_clause};
use std::{
    fmt::Write as _,
    sync::atomic::{AtomicU32, Ordering},
};

/// How one design of a library batch ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The result was computed and stored.
    Computed,
    /// The stored result is current; nothing was computed.
    UpToDate,
    /// The program leaves the design out on purpose: there is no material to trace it in, or its
    /// stone cannot be rebuilt exactly. `SkippedDesigns` holds the reason.
    Skipped,
    /// The design was replaced or edited after it was resolved, so nothing was stored; the next
    /// run resolves it afresh.
    Stale,
    /// The design was deleted after the batch listed it.
    Gone,
    /// The design could not be resolved, computed or stored.
    Failed,
    /// The batch was cancelled while this design was worked on; nothing was stored.
    Cancelled,
}

/// The counters of a batch, updated by every lane.
#[derive(Debug, Default)]
pub struct Tally {
    computed: AtomicU32,
    up_to_date: AtomicU32,
    skipped: AtomicU32,
    stale: AtomicU32,
    gone: AtomicU32,
    failed: AtomicU32,
}

impl Tally {
    /// Counts one design that ended as `outcome`.
    ///
    /// A cancelled design counts nowhere: it stays for the next run.
    pub fn account(&self, outcome: Outcome) {
        let counter = match outcome {
            Outcome::Computed => &self.computed,
            Outcome::UpToDate => &self.up_to_date,
            Outcome::Skipped => &self.skipped,
            Outcome::Stale => &self.stale,
            Outcome::Gone => &self.gone,
            Outcome::Failed => &self.failed,
            Outcome::Cancelled => return,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    /// The counters as they are now.
    #[must_use]
    pub fn counts(&self) -> Counts {
        Counts {
            computed: self.computed.load(Ordering::Relaxed),
            up_to_date: self.up_to_date.load(Ordering::Relaxed),
            skipped: self.skipped.load(Ordering::Relaxed),
            stale: self.stale.load(Ordering::Relaxed),
            gone: self.gone.load(Ordering::Relaxed),
            failed: self.failed.load(Ordering::Relaxed),
        }
    }
}

/// A reading of a [`Tally`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Designs that ended as [`Outcome::Computed`].
    pub computed: u32,
    /// Designs that ended as [`Outcome::UpToDate`].
    pub up_to_date: u32,
    /// Designs that ended as [`Outcome::Skipped`].
    pub skipped: u32,
    /// Designs that ended as [`Outcome::Stale`].
    pub stale: u32,
    /// Designs that ended as [`Outcome::Gone`].
    pub gone: u32,
    /// Designs that ended as [`Outcome::Failed`].
    pub failed: u32,
}

impl Counts {
    /// The designs a lane finished, whatever became of them.
    #[must_use]
    pub const fn completed(&self) -> u32 {
        self.computed
            .saturating_add(self.up_to_date)
            .saturating_add(self.skipped)
            .saturating_add(self.stale)
            .saturating_add(self.gone)
            .saturating_add(self.failed)
    }

    /// The designs of a batch of `design_total` that no lane finished.
    #[must_use]
    pub const fn not_reached(&self, design_total: u32) -> u32 {
        design_total.saturating_sub(self.completed())
    }
}

/// What a finished batch tells the cutter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesignReport {
    /// "tilt curves" or "RI ranges".
    pub what: &'static str,
    /// What became of the designs.
    pub counts: Counts,
    /// The designs the batch was started with.
    pub design_total: u32,
    /// Designs whose geometry came from the angle table.
    pub angle_table: usize,
    /// Whether the batch was cancelled.
    pub cancelled: bool,
    /// Sentences after the line, each with a leading space; empty for none.
    pub details: String,
}

impl DesignReport {
    /// The result line of the batch dialog.
    #[must_use]
    pub fn line(&self) -> String {
        let counts = &self.counts;
        let computed = usize::try_from(counts.computed).unwrap_or(usize::MAX);
        let mut line = format!("Computed {} for {}", self.what, designs_text(computed));
        // Writing into a `String` cannot fail.
        if counts.up_to_date > 0 {
            let _ = write!(line, ", {} already up to date", counts.up_to_date);
        }
        if counts.failed > 0 {
            let _ = write!(line, ", {} failed", counts.failed);
        }
        if counts.stale > 0 {
            let _ = write!(
                line,
                ", {} changed meanwhile (run again to compute them)",
                counts.stale
            );
        }
        line.push_str(&angle_table_summary(self.angle_table));
        line.push_str(&not_reached_clause(counts.not_reached(self.design_total)));
        if self.cancelled {
            line.push_str(" (cancelled)");
        }
        line.push('.');
        line.push_str(&self.details);
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::batch::lanes::lost_lanes_sentence;

    /// A report of `what` with `counts` over `design_total` designs.
    fn report(what: &'static str, counts: Counts, design_total: u32) -> DesignReport {
        DesignReport {
            what,
            counts,
            design_total,
            ..DesignReport::default()
        }
    }

    fn computed(computed: u32) -> Counts {
        Counts {
            computed,
            ..Counts::default()
        }
    }

    #[test]
    fn the_line_names_what_was_not_reached() {
        let table = [
            (
                DesignReport {
                    cancelled: true,
                    ..report("tilt curves", computed(120), 2100)
                },
                "Computed tilt curves for 120 designs, 1980 not reached (cancelled).",
            ),
            (
                report("tilt curves", computed(1), 1),
                "Computed tilt curves for 1 design.",
            ),
            (
                report("RI ranges", computed(12), 12),
                "Computed RI ranges for 12 designs.",
            ),
            (
                DesignReport {
                    cancelled: true,
                    ..report(
                        "RI ranges",
                        Counts {
                            up_to_date: 3,
                            failed: 2,
                            stale: 1,
                            ..computed(1)
                        },
                        7,
                    )
                },
                "Computed RI ranges for 1 design, 3 already up to date, 2 failed, 1 changed \
                 meanwhile (run again to compute them) (cancelled).",
            ),
            (
                DesignReport {
                    angle_table: 4,
                    cancelled: true,
                    details: " Skipped 1 design: 1 without a material or a refractive index."
                        .to_string(),
                    ..report(
                        "RI ranges",
                        Counts {
                            up_to_date: 1,
                            failed: 2,
                            stale: 3,
                            ..computed(5)
                        },
                        20,
                    )
                },
                "Computed RI ranges for 5 designs, 1 already up to date, 2 failed, 3 changed \
                 meanwhile (run again to compute them), 4 from the angle table (no usable design \
                 file), 9 not reached (cancelled). Skipped 1 design: 1 without a material or a \
                 refractive index.",
            ),
            (
                report(
                    "tilt curves",
                    Counts {
                        skipped: 1,
                        gone: 1,
                        ..computed(1)
                    },
                    3,
                ),
                "Computed tilt curves for 1 design.",
            ),
            (
                report("tilt curves", Counts::default(), 0),
                "Computed tilt curves for 0 designs.",
            ),
            (
                DesignReport {
                    details: lost_lanes_sentence(1, 4, false),
                    ..report("tilt curves", computed(1), 5)
                },
                "Computed tilt curves for 1 design, 4 not reached. Part of the batch stopped \
                 because of an internal error. Run it again for the rest.",
            ),
        ];
        for (report, expected) in table {
            assert_eq!(report.line(), expected);
        }
    }

    #[test]
    fn every_outcome_but_a_cancel_completes_its_design() {
        let tally = Tally::default();
        for outcome in [
            Outcome::Computed,
            Outcome::UpToDate,
            Outcome::Skipped,
            Outcome::Stale,
            Outcome::Gone,
            Outcome::Failed,
            Outcome::Cancelled,
            Outcome::Computed,
        ] {
            tally.account(outcome);
        }
        let counts = tally.counts();
        assert_eq!(
            counts,
            Counts {
                computed: 2,
                up_to_date: 1,
                skipped: 1,
                stale: 1,
                gone: 1,
                failed: 1,
            }
        );
        assert_eq!(counts.completed(), 7);
        assert_eq!(counts.not_reached(10), 3);
        assert_eq!(counts.not_reached(7), 0);
        assert_eq!(counts.not_reached(5), 0);

        let cancelled = Tally::default();
        cancelled.account(Outcome::Cancelled);
        assert_eq!(cancelled.counts(), Counts::default());
        assert_eq!(cancelled.counts().completed(), 0);
        assert_eq!(cancelled.counts().not_reached(10), 10);

        let full = Counts {
            computed: u32::MAX,
            failed: 1,
            ..Counts::default()
        };
        assert_eq!(full.completed(), u32::MAX);
    }
}
