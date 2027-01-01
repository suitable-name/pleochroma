//! What a landed frame means for the provisional slice.
//!
//! It decides whether the session asks for its picture again, still waits for it or is
//! stale, which planes belong to the picture, and whether the frame answers a depth edit.

use super::{
    ProvisionalSlice, frame_updates_mast_cache, keep_allowed, scale_reference_mast,
    session_outlives,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{AlignedMasts, Design};
use pleochroma_solid::{
    facet_map::FacetMap,
    live_update::{CutLimit, limit_visible_tiers},
};

/// What a landed solid-preview frame asks of a live provisional session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LandedAction {
    /// Nothing to do: the frame is the provisional picture itself, or a provisional
    /// replan is already on its way.
    Ignore,
    /// A frame of the committed design replaced the provisional picture: render the
    /// provisional design again.
    Resubmit,
    /// The committed design moved on since the session began: the session is stale.
    Discard,
}

/// How many planes the stone of `design` has when the Cut slider cuts it back to
/// `cut_steps` cutting steps (`None`: the finished stone).
///
/// These are the preform's planes plus the facets of the tiers those steps have cut,
/// numbered as the frame's facet ids are ([`FacetMap::from_design_cut`]), so the count is
/// right for the cutting-order cut of a design with concave tiers too, where the shown
/// tiers are not a prefix of the stored ones. `0` when `masts` do not fit the design.
#[must_use]
pub fn expected_plane_count(
    design: &Design,
    masts: &[SolvedTier],
    cut_steps: Option<usize>,
) -> usize {
    let limit = cut_steps.map_or(CutLimit::Finished, CutLimit::Steps);
    let visible = limit_visible_tiers(design, limit);
    AlignedMasts::new(design, masts).map_or(0, |masts| {
        FacetMap::from_design_cut(design, &masts, &[], visible.as_deref()).facet_count()
    })
}

/// Whether an aligned provisional frame answers a pending depth edit with a facet on the
/// stone.
///
/// A matching frame consumes the request even when no facet survives; missing or stale
/// evidence leaves it pending for the frame that answers the edit. A scale reference is
/// solved as an absolute mast, while the request keeps its signed value.
fn depth_cut_completed(
    pending: &mut Option<f64>,
    requested: Option<f64>,
    landed: Option<f64>,
    surviving: Option<usize>,
) -> bool {
    let Some(expected) = *pending else {
        return false;
    };
    let tolerance = 1.0e-9 * expected.abs().max(1.0e-12);
    let requested_matches = requested.is_some_and(|value| {
        value.is_finite() && expected.is_finite() && (value - expected).abs() <= tolerance
    });
    let landed_matches = landed.is_some_and(|value| {
        value.is_finite() && expected.is_finite() && (value - expected.abs()).abs() <= tolerance
    });
    if surviving.is_none() || !requested_matches || !landed_matches {
        return false;
    }
    *pending = None;
    keep_allowed(surviving)
}

impl ProvisionalSlice {
    /// Notes that a replan of the design was just submitted: Keep waits for its frame.
    pub const fn await_frame(&mut self) {
        self.awaiting = true;
    }

    /// Stops waiting: the queued replan was replaced by one of the committed design.
    pub const fn stop_awaiting(&mut self) {
        self.awaiting = false;
    }

    /// Whether a submitted replan has not been answered yet.
    #[must_use]
    pub const fn is_awaiting(&self) -> bool {
        self.awaiting
    }

    /// A provisional frame stamped `frame_generation` arrived. The wait ends only for a
    /// `planned` frame (the answer to a replan; a camera-follow frame carries the same
    /// tag without being one) of the current revision.
    pub fn frame_arrived(&mut self, frame_generation: u64, planned: bool) {
        if planned && self.answers(frame_generation) {
            self.awaiting = false;
        }
    }

    /// What a landed frame stamped `frame_generation` asks for while the editor stands at
    /// `current_generation`.
    ///
    /// A frame with a provisional tag is the provisional picture, so a provisional replan
    /// never causes another one: only committed frames ask to resubmit.
    #[must_use]
    pub const fn landed_action(
        &self,
        current_generation: u64,
        frame_generation: u64,
    ) -> LandedAction {
        if !session_outlives(self.base_generation, current_generation) {
            LandedAction::Discard
        } else if self.awaiting || !frame_updates_mast_cache(frame_generation) {
            LandedAction::Ignore
        } else {
            LandedAction::Resubmit
        }
    }

    /// Records the Cut slider's cut of the replan being submitted. Returns whether it
    /// moved: planes held from the old cut must not be drawn at the new one.
    pub fn set_cut_steps(&mut self, cut_steps: Option<usize>) -> bool {
        std::mem::replace(&mut self.cut_steps, cut_steps) != cut_steps
    }

    /// Whether `plane_count` planes of a frame stamped `frame_generation` are this design
    /// at the cut of the latest replan.
    #[must_use]
    pub fn accepts_planes(&self, frame_generation: u64, plane_count: usize) -> bool {
        self.answers(frame_generation)
            && self.current_masts().is_some_and(|masts| {
                expected_plane_count(&self.design, masts, self.cut_steps) == plane_count
            })
    }

    /// Whether the frame noted by the last [`Self::take_outline_update`] is the first to
    /// show the pinned depth with a facet on the stone. `true` once per depth edit.
    pub fn take_depth_cut(&mut self) -> bool {
        let requested = self.tier().and_then(scale_reference_mast);
        let landed = self
            .current_masts()
            .and_then(|masts| masts.get(self.tier_index))
            .map(|solved| solved.mast);
        let surviving = self.current_survival();
        depth_cut_completed(&mut self.pending_depth_mast, requested, landed, surviving)
    }
}

#[cfg(test)]
mod tests {
    use super::depth_cut_completed;

    #[test]
    fn a_matching_depth_edit_emits_even_when_a_facet_already_survived() {
        let mut pending = Some(0.5);
        assert!(depth_cut_completed(
            &mut pending,
            Some(0.5),
            Some(0.5),
            Some(2)
        ));
        assert_eq!(pending, None);
    }

    #[test]
    fn depth_completion_requires_a_pending_matching_request_and_landed_mast() {
        let mut pending = None;
        assert!(!depth_cut_completed(
            &mut pending,
            Some(0.5),
            Some(0.5),
            Some(1)
        ));
        pending = Some(0.5);
        assert!(!depth_cut_completed(
            &mut pending,
            Some(0.5),
            Some(0.6),
            Some(1)
        ));
        assert_eq!(pending, Some(0.5));
        assert!(!depth_cut_completed(
            &mut pending,
            Some(0.6),
            Some(0.5),
            Some(1)
        ));
        assert_eq!(pending, Some(0.5));
    }

    #[test]
    fn unknown_survivors_keep_the_request_but_empty_survivors_consume_it() {
        let mut pending = Some(0.5);
        assert!(!depth_cut_completed(
            &mut pending,
            Some(0.5),
            Some(0.5),
            None
        ));
        assert_eq!(pending, Some(0.5));
        assert!(!depth_cut_completed(
            &mut pending,
            Some(0.5),
            Some(0.5),
            Some(0)
        ));
        assert_eq!(pending, None);
    }

    #[test]
    fn a_negative_scale_reference_matches_its_positive_solved_mast() {
        let mut pending = Some(-0.5);
        assert!(depth_cut_completed(
            &mut pending,
            Some(-0.5),
            Some(0.5),
            Some(1)
        ));
        assert_eq!(pending, None);
    }
}
