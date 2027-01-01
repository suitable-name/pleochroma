//! The bounded list of the best distinct states a run keeps.
//!
//! It holds the candidates a run asked for ([`super::OptimizeOptions::keep_candidates`]) and
//! the reserve the full-fidelity gate falls back on ([`super::OptimizeOptions::pool_capacity`]).
//!
//! A *state* is the vector of every free tier's angle, in the order of the run's free
//! tier list, with its fast-fidelity score (lower is better). Two states are *distinct*
//! when some angle differs by at least the separation (`min_step_deg` unless the
//! request says otherwise); otherwise one of them is redundant and the better one wins.
//! A run with no free angle at all (every variable is a depth) tells its states apart
//! by their pinned masts instead, see [`same_candidate`].
//!
//! The rule that keeps the list honest: an offered state is dropped when a similar
//! state with an equal or better score is already there, and when it is kept it evicts
//! every similar state with a worse score. So the entries are always pairwise
//! distinct, sorted best first (ties keep their arrival order), and at most
//! `capacity` long. Plain vectors only, so the list is deterministic.

/// A small tolerance so a step of exactly the separation, computed in floating
/// point, still counts as "at least the separation".
const SEPARATION_TOLERANCE_DEG: f64 = 1e-9;

/// The smallest separation a pool accepts; a zero or negative one would make two
/// identical states "distinct".
const MIN_SEPARATION_DEG: f64 = 1e-6;

/// The relative difference below which two pinned masts count as the same depth when a run
/// has no free angle to tell its states apart by.
const SAME_MAST_RELATIVE_TOLERANCE: f64 = 1e-5;

/// The absolute floor of the mast comparison, so two masts of zero are the same depth.
const SAME_MAST_FLOOR: f64 = 1e-9;

/// `separation_deg` as the pool and the multi-start driver read it: a non-finite value or
/// one below the smallest separation becomes the smallest, so both use one figure.
pub(super) const fn sanitised_separation(separation_deg: f64) -> f64 {
    if separation_deg.is_finite() {
        separation_deg.max(MIN_SEPARATION_DEG)
    } else {
        MIN_SEPARATION_DEG
    }
}

/// One state in the pool.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PoolEntry {
    /// Every free tier's angle, in free-tier order.
    pub(super) angles: Vec<f64>,
    /// Exact accepted authored state (absent only in synthetic test engines).
    pub(super) design: Option<crate::design::Design>,
    /// The state's fast-fidelity score.
    pub(super) score: f32,
    /// The start of the run the state was seen on, numbered like
    /// [`OptimizeResult::best_start`](super::OptimizeResult::best_start) (`0` for a
    /// single-start run).
    pub(super) start: usize,
}

impl PoolEntry {
    /// This entry as seen on start `start`.
    pub(super) const fn on_start(mut self, start: usize) -> Self {
        self.start = start;
        self
    }
}

/// The bounded list of best distinct states. A pool with capacity one or less is disabled
/// and ignores every offer. A real run always keeps a reserve, see
/// [`super::OptimizeOptions::pool_capacity`].
#[derive(Debug, Clone)]
pub(super) struct CandidatePool {
    capacity: usize,
    separation_deg: f64,
    entries: Vec<PoolEntry>,
    /// The start every state offered from now on is seen on ([`PoolEntry::start`]).
    start: usize,
}

/// Whether no angle of `a` and `b` differs by `separation_deg`: the two states are
/// the same candidate for the user's purposes. States of different length are never
/// similar.
pub(super) fn similar(separation_deg: f64, a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| (x - y).abs() < separation_deg - SEPARATION_TOLERANCE_DEG)
}

/// Whether no pinned mast of `a` and `b` differs (within [`SAME_MAST_RELATIVE_TOLERANCE`]). Only a
/// mast-only run reads this, see [`same_candidate`]; a missing design (a synthetic test
/// engine) counts as the same depths.
fn same_depths(a: Option<&crate::design::Design>, b: Option<&crate::design::Design>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            a.tiers.len() == b.tiers.len()
                && a.tiers
                    .iter()
                    .zip(&b.tiers)
                    .all(|(a, b)| match (&a.constraint, &b.constraint) {
                        (
                            pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(x),
                            pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(y),
                        ) => {
                            (x - y).abs()
                                < SAME_MAST_RELATIVE_TOLERANCE
                                    * x.abs().max(y.abs()).max(SAME_MAST_FLOOR)
                        }
                        _ => a.constraint == b.constraint,
                    })
        }
        _ => true,
    }
}

/// Whether `entry` and the state `(angles, design)` are the same candidate for the user's
/// purposes: no free angle differs by the separation and, only when the run has no free
/// angle at all, no pinned mast differs either.
///
/// A run with free angles reads the angles alone. Each state of such a run has its own
/// masts (a turned anchored tier's mast follows its hinge), so comparing masts would split
/// one basin into many candidates. A run whose variables are all depths has empty angle
/// vectors, so there the masts are the state.
fn same_candidate(
    separation_deg: f64,
    entry: &PoolEntry,
    angles: &[f64],
    design: Option<&crate::design::Design>,
) -> bool {
    similar(separation_deg, &entry.angles, angles)
        && (!angles.is_empty() || same_depths(entry.design.as_ref(), design))
}

impl CandidatePool {
    /// A pool keeping at most `capacity` states at least `separation_deg` apart.
    pub(super) const fn new(capacity: usize, separation_deg: f64) -> Self {
        Self {
            capacity,
            separation_deg: sanitised_separation(separation_deg),
            entries: Vec::new(),
            start: 0,
        }
    }

    /// This pool with every state offered from now on seen on start `start`: a descent that
    /// continues a pool of earlier starts numbers its own after them.
    pub(super) const fn offering_on_start(mut self, start: usize) -> Self {
        self.start = start;
        self
    }

    /// This pool with every kept state's start raised by `by`: the states of a descent whose
    /// starts are numbered after the starts of an earlier one.
    pub(super) fn shifted_starts(mut self, by: usize) -> Self {
        for entry in &mut self.entries {
            entry.start += by;
        }
        self
    }

    /// Whether this pool keeps anything at all.
    pub(super) const fn is_enabled(&self) -> bool {
        self.capacity > 1
    }

    /// The kept states, best first (for the tests; a run reads them through
    /// [`Self::rivals_for_design`]).
    #[cfg(test)]
    pub(super) fn entries(&self) -> &[PoolEntry] {
        &self.entries
    }

    /// The kept states, best first, consuming the pool: what a multi-start run merges
    /// into one pool by offering them in start order.
    pub(super) fn into_entries(self) -> Vec<PoolEntry> {
        self.entries
    }

    /// Offers one scored state. Ignored when the pool is disabled or the score is not
    /// finite; see the module docs for the keep/evict rule.
    #[cfg(test)]
    pub(super) fn offer(&mut self, angles: Vec<f64>, score: f32) {
        self.offer_entry(PoolEntry {
            angles,
            score,
            design: None,
            start: self.start,
        });
    }

    /// Offers the state of `design`: its free angles and `score`. The design is cloned only
    /// when the pool keeps the state, so an offer that is dropped costs nothing.
    pub(super) fn offer_design(
        &mut self,
        design: &crate::design::Design,
        free: &[usize],
        score: f32,
    ) {
        let angles: Vec<f64> = free.iter().map(|&i| design.tiers[i].angle_deg).collect();
        if self.admits(&angles, Some(design), score) {
            self.keep(PoolEntry {
                angles,
                score,
                design: Some(design.clone()),
                start: self.start,
            });
        }
    }

    pub(super) fn offer_entry(&mut self, offered: PoolEntry) {
        if self.admits(&offered.angles, offered.design.as_ref(), offered.score) {
            self.keep(offered);
        }
    }

    /// Whether a state with these `angles`, `design` and `score` would be kept: the pool is
    /// enabled, the score is finite and no similar entry with an equal or better score is
    /// there.
    fn admits(&self, angles: &[f64], design: Option<&crate::design::Design>, score: f32) -> bool {
        self.is_enabled()
            && score.is_finite()
            && !self.entries.iter().any(|entry| {
                entry.score <= score && same_candidate(self.separation_deg, entry, angles, design)
            })
    }

    /// Inserts an offered state that [`Self::admits`] accepted.
    fn keep(&mut self, offered: PoolEntry) {
        let PoolEntry {
            angles,
            score,
            design,
            start,
        } = offered;
        let separation = self.separation_deg;
        // Every similar entry left has a worse score than this one: evict them all.
        let mut kept: Vec<PoolEntry> = std::mem::take(&mut self.entries)
            .into_iter()
            .filter(|entry| !same_candidate(separation, entry, &angles, design.as_ref()))
            .collect();
        let position = kept.partition_point(|entry| entry.score <= score);
        kept.insert(
            position,
            PoolEntry {
                angles,
                design,
                score,
                start,
            },
        );
        kept.truncate(self.capacity);
        self.entries = kept;
    }

    /// The kept states other than `best` itself (and anything that is the same candidate,
    /// see [`same_candidate`]), best first, at most `capacity - 1` of them: the
    /// alternatives to the run's end point, which the caller already holds as a design.
    pub(super) fn rivals_for_design(
        self,
        best: &crate::design::Design,
        free: &[usize],
    ) -> Vec<PoolEntry> {
        let angles: Vec<_> = free.iter().map(|&i| best.tiers[i].angle_deg).collect();
        self.entries
            .into_iter()
            .filter(|entry| !same_candidate(self.separation_deg, entry, &angles, Some(best)))
            .take(self.capacity.saturating_sub(1))
            .collect()
    }

    /// [`Self::rivals_for_design`] with the kept state that is the same candidate as `lead`
    /// moved to the front, when the pool holds one and it is not `best` itself.
    ///
    /// A keep-look run that descended twice ends on the better of its two end points by
    /// `Fast` score and reads the other one first among the alternatives, so the `Full` gate
    /// judges both end points before any state the descents merely passed through. No state
    /// is added: the lead is found among the kept states by the pool's own rule
    /// ([`same_candidate`]), so the alternatives stay the separation apart.
    pub(super) fn rivals_led_by(
        self,
        best: &crate::design::Design,
        lead: &crate::design::Design,
        free: &[usize],
    ) -> Vec<PoolEntry> {
        let angles_of = |design: &crate::design::Design| -> Vec<f64> {
            free.iter().map(|&i| design.tiers[i].angle_deg).collect()
        };
        self.rivals_led_by_angles(
            (&angles_of(best), Some(best)),
            (&angles_of(lead), Some(lead)),
        )
    }

    /// [`Self::rivals_led_by`] on the two states as free-angle vectors with their designs
    /// (absent only for a synthetic test engine).
    pub(super) fn rivals_led_by_angles(
        self,
        (best_angles, best): (&[f64], Option<&crate::design::Design>),
        (lead_angles, lead): (&[f64], Option<&crate::design::Design>),
    ) -> Vec<PoolEntry> {
        let Self {
            capacity,
            separation_deg,
            entries,
            ..
        } = self;
        let mut rivals: Vec<PoolEntry> = entries
            .into_iter()
            .filter(|entry| !same_candidate(separation_deg, entry, best_angles, best))
            .collect();
        // The lead comes first before the list is cut to its length, so a lead far down the
        // list is not lost to the cut.
        if let Some(at) = rivals
            .iter()
            .position(|entry| same_candidate(separation_deg, entry, lead_angles, lead))
        {
            rivals[..=at].rotate_right(1);
        }
        rivals.truncate(capacity.saturating_sub(1));
        rivals
    }

    /// The kept states other than `best_angles` itself (and anything similar to it),
    /// best first, at most `capacity - 1` of them: the alternatives to the run's end
    /// point, which the caller already holds as a design.
    #[cfg(test)]
    pub(super) fn rivals(self, best_angles: &[f64]) -> Vec<PoolEntry> {
        let Self {
            capacity,
            separation_deg,
            entries,
            ..
        } = self;
        entries
            .into_iter()
            .filter(|entry| !similar(separation_deg, &entry.angles, best_angles))
            .take(capacity.saturating_sub(1))
            .collect()
    }
}

#[cfg(test)]
mod tests;
