//! The cached solve a tier table keeps after an edit: the masts it was solved for and the
//! tier ids they belong to.
//!
//! A row list built before the next solve lands reads its stale masts through [`LastSolve`].
//! A row takes the mast of its own [`TierId`], so a move, an insert or a removal between the
//! solve and the refresh never puts one tier's reading on another tier.

use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{Design, TierId};

/// The last completed solve's readings, tagged with the tier ids they were solved for.
///
/// Built with [`Self::new`]; a caller stores this value beside the design's solve result and
/// hands it to [`super::tier_items_stale_with_last_solved`] after an edit. Positions and
/// lengths do not decide: a row looks its reading up by its tier's id, and the millimetre
/// scale is read only when the ids still match the design's layout ([`Self::is_for`]).
#[derive(Debug, Clone)]
pub struct LastSolve {
    tier_ids: Vec<TierId>,
    solved: Vec<SolvedTier>,
}

/// Two cached solves are equal when their tier ids and every reading's mast (bit for bit),
/// strategy and detail agree. [`SolvedTier`] carries no equality of its own.
impl PartialEq for LastSolve {
    fn eq(&self, other: &Self) -> bool {
        self.tier_ids == other.tier_ids
            && self.solved.len() == other.solved.len()
            && self.solved.iter().zip(&other.solved).all(|(a, b)| {
                a.mast.to_bits() == b.mast.to_bits()
                    && a.strategy == b.strategy
                    && a.detail == b.detail
            })
    }
}

impl LastSolve {
    /// The readings `solved` for `design`, or `None` when they cannot be paired with its
    /// tiers: a list of another length, or a design whose tier at some position has no id.
    #[must_use]
    pub fn new(design: &Design, solved: Vec<SolvedTier>) -> Option<Self> {
        if solved.len() != design.tiers.len() {
            return None;
        }
        let tier_ids: Vec<TierId> = (0..solved.len())
            .map(|index| design.tier_id_at(index))
            .collect::<Option<_>>()?;
        Some(Self { tier_ids, solved })
    }

    /// The solved readings, one per tier, in the order of [`Self::tier_ids`].
    #[must_use]
    pub fn solved(&self) -> &[SolvedTier] {
        &self.solved
    }

    /// The [`TierId`]s the readings were solved for, in the order of [`Self::solved`].
    #[must_use]
    pub fn tier_ids(&self) -> &[TierId] {
        &self.tier_ids
    }

    /// The reading solved for the tier `id`, or `None` when this solve was taken before that
    /// tier existed.
    #[must_use]
    pub fn of_tier(&self, id: TierId) -> Option<&SolvedTier> {
        let index = self
            .tier_ids
            .iter()
            .position(|&solved_id| solved_id == id)?;
        self.solved.get(index)
    }

    /// Whether `design` has the same tier ids in the same order as this solve, so the
    /// readings describe its current layout and the millimetre scale can be read from them.
    #[must_use]
    pub fn is_for(&self, design: &Design) -> bool {
        design.tiers.len() == self.tier_ids.len()
            && self
                .tier_ids
                .iter()
                .enumerate()
                .all(|(index, &id)| design.tier_id_at(index) == Some(id))
    }
}
