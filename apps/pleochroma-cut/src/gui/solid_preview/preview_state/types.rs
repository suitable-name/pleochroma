//! The small shared value types the request/response plumbing of this module is built from.
//!
//! They are the orbit camera pose, the facet-overlay update payload and the per-frame pick buffer
//! (re-exported from `pleochroma_solid::preview`), plus the desktop's own shared-state handles.

use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

pub use pleochroma_solid::preview::{CameraPose, FacetOverlay, FrameGeometry, PickBuffer};

/// One solve kept in the [`SolidLastSolved`] cache: the masts, the editor generation they
/// describe and the design they were solved for.
#[derive(Debug, Clone)]
pub struct LastSolved {
    /// The editor generation the masts describe: a solve for an older design cannot
    /// overwrite the masts of a newer one, and a reader that needs one design's masts matches
    /// this generation.
    pub generation: u64,
    /// The solve, one entry per tier of [`Self::design`].
    pub masts: Vec<SolvedTier>,
    /// The design the masts were solved for, when the writer knew it. A replan of a design that
    /// `Design::solves_like` this one needs no solve at all
    /// (`gui::editor::view::viewport`'s `replan_basis_for_cache`); `None` cannot prove that, so
    /// such a replan chains and solves.
    pub design: Option<Arc<Design>>,
    /// Every tier index an edit touched since these masts were solved.
    /// The stale tier list takes a row's mast from this solve only when no
    /// edit since it named the row, so a second edit cannot bring back the mast of a row the
    /// first one changed. A newer solve replaces the whole entry, which empties the set.
    pub dirty_since: BTreeSet<usize>,
}

impl LastSolved {
    /// Adds `dirty` to [`Self::dirty_since`] and returns the whole set: the rows whose masts
    /// this solve no longer describes.
    pub fn accumulate_dirty(&mut self, dirty: &BTreeSet<usize>) -> BTreeSet<usize> {
        self.dirty_since.extend(dirty.iter().copied());
        self.dirty_since.clone()
    }

    /// The masts of `generation` solved for `design`.
    #[must_use]
    pub const fn for_design(generation: u64, masts: Vec<SolvedTier>, design: Arc<Design>) -> Self {
        Self {
            generation,
            masts,
            design: Some(design),
            dirty_since: BTreeSet::new(),
        }
    }

    /// The masts of `generation` when the design they were solved for is not at hand.
    #[must_use]
    pub const fn without_design(generation: u64, masts: Vec<SolvedTier>) -> Self {
        Self {
            generation,
            masts,
            design: None,
            dirty_since: BTreeSet::new(),
        }
    }

    /// The same solve under a newer `generation`: a finish-only edit moves no mast, so the
    /// masts and the design they were solved for stay.
    #[must_use]
    pub const fn restamped(mut self, generation: u64) -> Self {
        self.generation = generation;
        self
    }
}

/// The shared cache backing [`super::request::ReplanRequest::last_solved`] across edits.
///
/// Kept outside `EditorState` (see the parent module's doc comment, "Where `last_solved` lives"),
/// shared between the sink (writer) and the editor's edit callbacks (reader). Each entry is
/// stamped with the editor generation its masts describe ([`LastSolved`]), so a solve for an
/// older design cannot overwrite the masts of a newer one.
pub type SolidLastSolved = Arc<Mutex<Option<LastSolved>>>;

/// Which tier owns each facet id of one frame, flat and concave.
///
/// The two tables travel and are stored together, so a click never reads them from
/// different frames.
///
/// `flat[id]` is `FacetMap::tier_of` (unchanged: `None` for a tool facet), `concave[id]`
/// the index into `Design::concave_tiers` (`Some` only for a tool facet). The tier TABLE
/// lists the concave tiers after the flat ones, so a concave index `c` sits at row
/// `design.tiers.len() + c`; [`table_position_of`] does that conversion.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FacetOwners {
    /// Facet id -> flat tier index.
    pub flat: Vec<Option<usize>>,
    /// Facet id -> concave tier index.
    pub concave: Vec<Option<usize>>,
}

impl FacetOwners {
    /// The tier-table row a click on `facet_id` selects, for a design that currently
    /// has `flat_count` flat and `concave_count` concave tiers; see [`table_position_of`].
    #[must_use]
    pub fn table_position(
        &self,
        facet_id: usize,
        flat_count: usize,
        concave_count: usize,
    ) -> Option<usize> {
        table_position_of(
            self.flat.get(facet_id).copied().flatten(),
            self.concave.get(facet_id).copied().flatten(),
            flat_count,
            concave_count,
        )
    }

    /// Whether the frame these owners belong to names, for `facet_id`, a tier the design no
    /// longer has: a flat index past `flat_count` or a concave one past `concave_count`.
    /// A click on such a facet resolves against a stone that is gone and changes nothing.
    #[must_use]
    pub fn owner_is_stale(&self, facet_id: usize, flat_count: usize, concave_count: usize) -> bool {
        self.flat
            .get(facet_id)
            .copied()
            .flatten()
            .is_some_and(|tier| tier >= flat_count)
            || self
                .concave
                .get(facet_id)
                .copied()
                .flatten()
                .is_some_and(|tier| tier >= concave_count)
    }
}

/// The tier-table row a click on a facet selects. A flat owner wins and maps to its own
/// index; otherwise a concave owner `c` maps to row `flat_count + c`. A stale owner, flat or
/// concave (an index past the design's CURRENT tier count, because the design changed after
/// the frame was drawn) yields `None`, so a click never selects the wrong or a missing row.
#[must_use]
pub const fn table_position_of(
    flat: Option<usize>,
    concave: Option<usize>,
    flat_count: usize,
    concave_count: usize,
) -> Option<usize> {
    if let Some(tier) = flat {
        // A flat owner past the CURRENT flat count is stale. Table row `flat_count` is the first
        // concave tier, so passing it through would select the wrong row.
        return if tier < flat_count { Some(tier) } else { None };
    }
    match concave {
        Some(tier) if tier < concave_count => Some(flat_count + tier),
        _ => None,
    }
}

/// The Solid viewport's shared pick-buffer/hover-text/facet-tier/geometry state.
///
/// The last rendered frame's [`PickBuffer`], its per-facet hover strings, its facet-id-to-tier
/// table and its [`FrameGeometry`]. They are written together as each frame lands and read
/// together by the Solid viewport's hover and click callbacks, so they travel as one struct.
pub struct SolidPickState {
    /// The last rendered frame's per-pixel facet-picking buffer.
    pub pick: Arc<Mutex<Option<PickBuffer>>>,
    /// The last rendered frame's per-facet hover strings, indexed by facet id.
    pub hover_text: Arc<Mutex<Arc<Vec<String>>>>,
    /// The last rendered frame's facet-id-to-tier tables (flat and concave), indexed by
    /// facet id.
    pub facet_owners: Arc<Mutex<Arc<FacetOwners>>>,
    /// The last rendered frame's mesh geometry, camera pose and raster size
    /// ([`FrameGeometry`]); stored in the same UI-thread closure that swaps `pick`,
    /// so it always belongs to the pick buffer above. `None` until a solid closed.
    pub geometry: Arc<Mutex<Option<FrameGeometry>>>,
}

#[cfg(test)]
mod tests {
    use super::{FacetOwners, table_position_of};

    #[test]
    fn a_flat_owner_keeps_its_own_index() {
        assert_eq!(table_position_of(Some(3), None, 8, 2), Some(3));
        // A flat owner wins even if a concave one were also listed.
        assert_eq!(table_position_of(Some(3), Some(0), 8, 2), Some(3));
    }

    #[test]
    fn a_concave_owner_sits_after_the_flat_rows() {
        assert_eq!(table_position_of(None, Some(0), 8, 2), Some(8));
        assert_eq!(table_position_of(None, Some(1), 8, 2), Some(9));
    }

    #[test]
    fn a_stale_concave_owner_selects_nothing() {
        // The design lost a concave tier after the frame was drawn.
        assert_eq!(table_position_of(None, Some(2), 8, 2), None);
        assert_eq!(table_position_of(None, Some(0), 8, 0), None);
        assert_eq!(table_position_of(None, None, 8, 2), None);
    }

    /// A flat owner is checked against the CURRENT flat count. After a flat tier was
    /// removed, old flat index 3 with three flat tiers left is the first concave row, and the
    /// click must select nothing instead of that row.
    #[test]
    fn a_stale_flat_owner_selects_nothing_and_never_the_first_concave_row() {
        assert_eq!(table_position_of(Some(3), None, 3, 2), None);
        assert_eq!(table_position_of(Some(7), None, 3, 2), None);
        assert_eq!(table_position_of(Some(2), None, 3, 2), Some(2));
        let owners = FacetOwners {
            flat: vec![Some(3)],
            concave: vec![None],
        };
        assert_eq!(owners.table_position(0, 3, 2), None);
    }

    /// A click on a facet whose owner the design no longer has is stale; one on a facet
    /// that never had a tier (a preform facet) is not.
    #[test]
    fn a_click_on_a_removed_tiers_facet_is_stale_and_a_tierless_facet_is_not() {
        let owners = FacetOwners {
            flat: vec![Some(3), Some(1), None, None],
            concave: vec![None, None, None, Some(1)],
        };
        assert!(owners.owner_is_stale(0, 3, 2), "flat tier 3 is gone");
        assert!(!owners.owner_is_stale(1, 3, 2), "flat tier 1 is there");
        assert!(
            !owners.owner_is_stale(2, 3, 2),
            "a preform facet has no tier"
        );
        assert!(owners.owner_is_stale(3, 3, 1), "concave tier 1 is gone");
        assert!(!owners.owner_is_stale(3, 3, 2));
    }

    #[test]
    fn owners_resolve_a_facet_id_and_ignore_an_out_of_range_one() {
        let owners = FacetOwners {
            flat: vec![Some(0), Some(1), None],
            concave: vec![None, None, Some(1)],
        };
        assert_eq!(owners.table_position(1, 8, 2), Some(1));
        assert_eq!(owners.table_position(2, 8, 2), Some(9));
        assert_eq!(owners.table_position(3, 8, 2), None);
    }
}
