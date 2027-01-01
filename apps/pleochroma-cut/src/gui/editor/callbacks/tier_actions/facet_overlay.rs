//! Shared facet-overlay state resubmitted by every hover/select/multi-select path.
//!
//! [`resubmit_facet_overlay`] and [`facet_map_from_aligned_solve`] are the two
//! primitives every selection, per-facet and solid-picking callback in this module
//! group goes through, so the merge-then-resubmit sequence and the "never trust a
//! stale solve" guard live in one place.
//!
//! The overlay state lives in `gui::solid_preview::facet_selection`, below the editor,
//! because the Diagram view's pointer callbacks merge into the same overlay: a diagram
//! hover must not replace the clicked facet's outline.

use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{AlignedMasts, Design};
use pleochroma_solid::live_update::{CutLimit, display_tools, limit_visible_tiers};

use crate::{
    MainWindow,
    gui::{
        editor::auto_solve,
        solid_preview::{cut_slider, facet_map::FacetMap, facet_selection},
    },
};

pub(in crate::gui::editor) use facet_selection::{
    resubmit_facet_overlay, resubmit_facet_overlay_from_map, set_hovered_facet,
};

/// Builds a [`FacetMap`] from `design` and the last solve, but only from masts that align with
/// `design`'s tiers (`AlignedMasts`, one mast per tier). A stale solve of the wrong length, left
/// over after a tier was added or removed, would put every highlight, hover and pick on the
/// wrong facet. Without aligned masts the map is `FacetMap::default()`: no facets, no preform
/// planes, so the overlay holds no flag and no id. `retarget_actions::setup_snapshot_callbacks`
/// does the same for its own read.
///
/// The map numbers the facets of the frame on screen: with the Cut slider cutting a design
/// back, that frame holds only some of the tiers' planes and the finished stone's
/// numbering would light the wrong facets ([`facet_map_for_limit`]).
///
/// The cut is the slider's. While the frame on screen is not yet the stone of that cut (the
/// replan is still behind the slider) the map is empty: its ids would not name the facets
/// of the stone shown, and the worker drops an overlay it cannot stamp.
pub(super) fn facet_map_from_aligned_solve(ui: &MainWindow, design: &Design) -> FacetMap {
    let limit = cut_slider::current_steps(ui, design).map_or(CutLimit::Finished, CutLimit::Steps);
    let solved = auto_solve::solid_last_solved()
        .and_then(|cache| {
            cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        })
        // The cache is tagged with its generation; only the masts matter here.
        .filter(|held| held.masts.len() == design.tiers.len())
        .map_or_default(|held| held.masts);
    let drawn = facet_selection::drawn_tiers();
    if drawn.as_deref() != limit_visible_tiers(design, limit).as_ref() {
        return FacetMap::default();
    }
    facet_map_for_limit(design, &solved, limit)
}

/// The facet map of the stone `limit` cuts, numbered the way the planner numbers the frame it
/// draws: the flat planes of the visible tiers and one facet per concave tool the cut has
/// resolved (`build_planned_frame`: `FacetMap::from_design_cut` with the plan's placements).
/// Pure, so the numbering is tested without a window.
#[must_use]
pub(super) fn facet_map_for_limit(
    design: &Design,
    solved: &[SolvedTier],
    limit: CutLimit,
) -> FacetMap {
    match AlignedMasts::new(design, solved) {
        Some(masts) => {
            let (_, placements) = display_tools(design, solved, limit);
            let visible = limit_visible_tiers(design, limit);
            FacetMap::from_design_cut(design, &masts, &placements, visible.as_deref())
        }
        // The rough rests on no mast: the planner draws the preform of a design that does not
        // solve, and its facets are numbered like this.
        None if !limit.shows_a_tier() => FacetMap::for_rough(design),
        // A solve that does not fit the design's tiers numbers nothing.
        None => FacetMap::default(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pleochroma_solid::preview::{
        CameraPose, PlanJob, ViewMode, ViewSerial, build_planned_frame, numbering_of_map,
        view::ReplanBasis,
    };

    use super::*;

    /// The frame the planner draws for `design` at the cut `steps`.
    fn planned(design: &Design, steps: Option<usize>) -> pleochroma_solid::preview::PlannedFrame {
        planned_at(design, steps, (16, 16))
    }

    /// [`planned`] at the raster `size`.
    fn planned_at(
        design: &Design,
        steps: Option<usize>,
        size: (u32, u32),
    ) -> pleochroma_solid::preview::PlannedFrame {
        planned_posed(design, steps, size, 0.0)
    }

    /// [`planned_at`] seen from `pitch` radians above the girdle.
    fn planned_posed(
        design: &Design,
        steps: Option<usize>,
        size: (u32, u32),
        pitch: f32,
    ) -> pleochroma_solid::preview::PlannedFrame {
        build_planned_frame(PlanJob {
            design: Arc::new(design.clone()),
            basis: ReplanBasis::FullSolve,
            camera: CameraPose {
                roll: 0.0,
                yaw: 0.0,
                pitch,
                distance: 5.0,
                pan: [0.0, 0.0],
            },
            size,
            selected_tier: None,
            n_d: design.effective_refractive_index(),
            view_mode: ViewMode::Solid,
            view_serial: ViewSerial::next(),
            generation: 0,
            tint_preform: true,
            enlarged_panel: None,
            cut_steps: steps,
        })
    }

    /// Masts that do not match the design number nothing (no preform plane, no facet).
    #[test]
    fn masts_that_do_not_match_the_design_give_an_empty_overlay_map() {
        let design = Design::concave_fixture();
        let solved = design.solve().expect("the fixture solves");

        let short = &solved[..solved.len() - 1];
        let stale = facet_map_for_limit(&design, short, CutLimit::Finished);
        assert_eq!(stale.facet_count(), 0);
        assert_eq!(stale.preform_plane_count(), 0);
        let none = facet_map_for_limit(&design, &[], CutLimit::Finished);
        assert_eq!(none.facet_count(), 0);
    }

    /// At the rough the overlay map is the preform's planes whatever the masts are, as the
    /// planner's own map is: no mast at all, and masts that do not fit.
    ///
    /// Fails when the rough of a design without usable masts has an empty overlay map (no
    /// preform flag, no hover, preform plane count 0).
    #[test]
    fn the_rough_overlay_map_is_the_preform_without_any_mast() {
        let design = Design::concave_fixture();
        let solved = design.solve().expect("the fixture solves");
        let planes = design.preform.plane_count();
        for masts in [&[][..], &solved[..solved.len() - 1]] {
            let map = facet_map_for_limit(&design, masts, CutLimit::Steps(0));
            assert_eq!(map.preform_plane_count(), planes);
            assert_eq!(map.facet_count(), planes);
            assert!(map.preform_facet_flags().iter().all(|&flag| flag));
        }
        let planned = planned(&design, Some(0));
        let map = facet_map_for_limit(&design, &[], CutLimit::Steps(0));
        assert_eq!(map.facet_count(), planned.tables.facet_count());
    }

    /// The overlay map carries the stamp of the planned frame's own tables, for the finished
    /// stone and for a stone cut back, on a design whose concave tools add facets. A map
    /// built without the plan's tool placements has fewer facets and another stamp, and the
    /// worker drops every overlay stamped with it.
    #[test]
    fn the_overlay_map_is_numbered_like_the_planned_frame() {
        let design = Design::concave_fixture();
        let solved = design.solve().expect("the fixture solves");
        let steps = [None, Some(design.preview_step_count() - 1), Some(1)];
        let mut with_tools = 0;
        for step in steps {
            let frame = planned(&design, step);
            let limit = step.map_or(CutLimit::Finished, CutLimit::Steps);
            let map = facet_map_for_limit(&design, &solved, limit);
            assert_eq!(
                numbering_of_map(&map),
                frame.tables.numbering(),
                "cut {step:?}: the overlay stamp must equal the frame's numbering"
            );
            assert_eq!(map.facet_count(), frame.tables.facet_count());
            with_tools += usize::from(!frame.placements.is_empty());
        }
        assert!(with_tools > 0, "the fixture must draw a concave tool");
    }

    /// Through `render_request`: a multi-selection stamped
    /// with the overlay map of a design with concave tools reaches the frame's style (the
    /// selected facets are drawn in another color), and the same overlay stamped with a map built
    /// without the plan's tool placements is dropped, leaving the picture as it was.
    ///
    /// Fails when `facet_map_for_limit` numbers the facets without the display tools'
    /// placements: the stamp then names another stone and the worker drops the real overlay.
    #[test]
    fn a_stamped_multi_selection_reaches_the_frame_and_a_wrong_stamp_is_dropped() {
        use pleochroma_solid::{
            mesh_cache::MeshCache,
            preview::{FacetOverlay, RedrawRequest, WorkerMemory, render_request},
            raster::SolidRasterizer,
        };

        let design = Design::concave_fixture();
        let solved = design.solve().expect("the fixture solves");
        let map = facet_map_for_limit(&design, &solved, CutLimit::Finished);
        let tool_free: Vec<u32> = (0..design.tiers.len())
            .flat_map(|tier| map.facets_of_tier(tier).iter().copied())
            .collect();
        assert!(!tool_free.is_empty(), "the premise: the tiers own facets");
        let overlay = |numbering: u64| FacetOverlay {
            multi_selected: tool_free.clone(),
            numbering: Some(numbering),
            ..FacetOverlay::default()
        };

        let mut cache = MeshCache::default();
        let mut raster = SolidRasterizer::one_pixel();
        let mut edges = SolidRasterizer::one_pixel();
        let mut memory = WorkerMemory::default();
        let frame = planned_at(&design, None, (96, 96));
        assert!(
            !frame.placements.is_empty(),
            "the fixture draws a concave tool"
        );
        render_request(
            &mut cache,
            &mut raster,
            &mut edges,
            &mut memory,
            RedrawRequest::Planned(Box::new(frame)),
        )
        .expect("a planned request resolves");
        let plain = raster.color().to_vec();

        // The map numbered without the plan's placements: another stamp.
        let masts = AlignedMasts::new(&design, &solved).expect("the masts fit the design");
        let visible = limit_visible_tiers(&design, CutLimit::Finished);
        let bare = FacetMap::from_design_cut(&design, &masts, &[], visible.as_deref());
        assert_ne!(
            numbering_of_map(&bare),
            numbering_of_map(&map),
            "the premise"
        );
        let dropped = render_request(
            &mut cache,
            &mut raster,
            &mut edges,
            &mut memory,
            RedrawRequest::UpdateFacetOverlay(overlay(numbering_of_map(&bare))),
        );
        assert!(
            dropped.is_none(),
            "an overlay of another numbering is dropped"
        );
        assert_eq!(raster.color(), plain.as_slice(), "the picture is untouched");

        render_request(
            &mut cache,
            &mut raster,
            &mut edges,
            &mut memory,
            RedrawRequest::UpdateFacetOverlay(overlay(numbering_of_map(&map))),
        )
        .expect("the overlay of the frame's own numbering is applied");
        assert_ne!(
            raster.color(),
            plain.as_slice(),
            "the multi-selection is drawn"
        );
    }

    /// The facet under every pixel of a square frame, row by row.
    struct Picks {
        ids: Vec<Option<u32>>,
        side: usize,
    }

    impl Picks {
        /// Whether a pixel of one of `facets` lies within `radius` pixels of pixel `at`.
        fn near(&self, at: usize, facets: &[u32], radius: usize) -> bool {
            let (x, y) = (at % self.side, at / self.side);
            let span = |c: usize| c.saturating_sub(radius)..=(c + radius).min(self.side - 1);
            span(y).any(|row| {
                span(x).any(|column| {
                    self.ids[row * self.side + column].is_some_and(|id| facets.contains(&id))
                })
            })
        }

        /// The pixels beside pixel `at`, inside the frame.
        fn beside(&self, at: usize) -> impl Iterator<Item = usize> {
            let (x, y, side) = (at % self.side, at / self.side, self.side);
            [
                (x > 0).then(|| at - 1),
                (x + 1 < side).then(|| at + 1),
                (y > 0).then(|| at - side),
                (y + 1 < side).then(|| at + side),
            ]
            .into_iter()
            .flatten()
        }

        /// The pixels of `facet` that touch a pixel whose facet passes `other`.
        fn border(&self, facet: u32, other: impl Fn(Option<u32>) -> bool) -> Vec<usize> {
            (0..self.ids.len())
                .filter(|&at| self.ids[at] == Some(facet))
                .filter(|&at| {
                    self.beside(at)
                        .any(|next| self.ids[next] != Some(facet) && other(self.ids[next]))
                })
                .collect()
        }

        /// The number of pixels of `facet`.
        fn area(&self, facet: u32) -> usize {
            self.ids.iter().filter(|&&id| id == Some(facet)).count()
        }

        /// The facet of `facets` that covers the most pixels, when one of them is seen.
        fn largest(&self, facets: impl Iterator<Item = u32>) -> Option<u32> {
            facets
                .filter(|&id| self.area(id) > 0)
                .max_by_key(|&id| self.area(id))
        }
    }

    /// Two facets apart from each other and an unselected neighbor of the first, chosen from
    /// what the plain frame shows, among `tier_facets`.
    fn two_apart_and_a_neighbor(picks: &Picks, tier_facets: &[u32]) -> (u32, u32, u32) {
        let first = picks
            .largest(tier_facets.iter().copied())
            .expect("a tier facet is seen");
        // Apart: at most a quarter of its border runs along the first (facets of a pointed
        // crown touch at the apex), so the first one's outline cannot pass for its own.
        let apart = |id: u32| {
            let border = picks.border(id, |_| true);
            let shared = border
                .iter()
                .filter(|&&at| picks.near(at, &[first], 3))
                .count();
            !border.is_empty() && shared * 4 <= border.len()
        };
        let second = picks
            .largest(
                tier_facets
                    .iter()
                    .copied()
                    .filter(|&id| id != first && apart(id)),
            )
            .expect("a second facet is seen apart from the first");
        let neighbor = tier_facets
            .iter()
            .copied()
            .find(|&id| {
                id != first
                    && id != second
                    && !picks.border(id, |next| next == Some(first)).is_empty()
                    && picks
                        .border(id, |_| true)
                        .iter()
                        .any(|&at| !picks.near(at, &[first, second], 3))
            })
            .expect("an unselected facet borders the first");
        (first, second, neighbor)
    }

    /// Two selected facets are both outlined and nothing else is. The facets
    /// are chosen from the plain frame's pick buffer before the overlay exists.
    ///
    /// Fails when only one of the two is drawn, or a facet that was not selected is.
    #[test]
    fn exactly_the_two_selected_facets_are_outlined() {
        use pleochroma_solid::{
            mesh_cache::MeshCache,
            preview::{FacetOverlay, RedrawRequest, WorkerMemory, render_request},
            raster::SolidRasterizer,
        };
        const SIDE: u32 = 256;

        let design = Design::concave_fixture();
        let solved = design.solve().expect("the fixture solves");
        let map = facet_map_for_limit(&design, &solved, CutLimit::Finished);
        let tier_facets: Vec<u32> = (0..design.tiers.len())
            .flat_map(|tier| map.facets_of_tier(tier).iter().copied())
            .collect();
        let preform = map.preform_facet_flags();

        let mut cache = MeshCache::default();
        let mut raster = SolidRasterizer::one_pixel();
        let mut edges = SolidRasterizer::one_pixel();
        let mut memory = WorkerMemory::default();
        let mut draw = |raster: &mut SolidRasterizer, request: RedrawRequest| {
            render_request(&mut cache, raster, &mut edges, &mut memory, request)
                .expect("the request draws")
        };
        let frame = planned_posed(&design, None, (SIDE, SIDE), 1.3);
        let drawn = draw(&mut raster, RedrawRequest::Planned(Box::new(frame)));
        let plain = raster.color().to_vec();
        // The pick buffer leaves the rasterizer with the finished frame.
        let picks = Picks {
            ids: (0..SIDE)
                .flat_map(|y| (0..SIDE).map(move |x| (x, y)))
                .map(|(x, y)| drawn.pick.facet_at(x, y))
                .collect(),
            side: SIDE as usize,
        };
        let (first, second, neighbor) = two_apart_and_a_neighbor(&picks, &tier_facets);

        let overlay = FacetOverlay {
            multi_selected: vec![first, second],
            numbering: Some(numbering_of_map(&map)),
            ..FacetOverlay::default()
        };
        draw(&mut raster, RedrawRequest::UpdateFacetOverlay(overlay));
        let changed: Vec<usize> = plain
            .as_chunks::<4>()
            .0
            .iter()
            .zip(raster.color().as_chunks::<4>().0)
            .enumerate()
            .filter(|(_, (before, after))| before != after)
            .map(|(at, _)| at)
            .collect();

        for &at in &changed {
            assert!(
                picks.near(at, &[first, second], 3),
                "pixel {at} changed away from both selected facets (neighbor {neighbor})"
            );
        }
        // A border toward a flat facet or the background; a concave tool's rim inside a facet
        // is not its outline.
        let flat = |next: Option<u32>| {
            next.is_none_or(|id| tier_facets.contains(&id) || preform[id as usize])
        };
        let mut outlined = vec![false; plain.len() / 4];
        for &at in &changed {
            outlined[at] = true;
        }
        for facet in [first, second] {
            let border = picks.border(facet, flat);
            let drawn = border
                .iter()
                .filter(|&&at| {
                    outlined[at]
                        || picks.beside(at).any(|next| {
                            outlined[next] || picks.beside(next).any(|far| outlined[far])
                        })
                })
                .count();
            assert!(
                !border.is_empty() && drawn * 4 >= border.len() * 3,
                "facet {facet} is outlined on {drawn} of {} border pixels",
                border.len()
            );
        }
    }

    /// The map of a design cut back to its first tiers numbers fewer facets than the
    /// finished one, and a tier the cut hides has none.
    #[test]
    fn a_cut_back_map_counts_only_the_drawn_tiers_facets() {
        let design = Design::concave_fixture();
        let solved = design.solve().expect("the fixture solves");
        let finished = facet_map_for_limit(&design, &solved, CutLimit::Finished);
        let cut = facet_map_for_limit(&design, &solved, CutLimit::Steps(1));
        assert!(cut.facet_count() < finished.facet_count());
        assert!(
            cut.facets_of_tier(design.tiers.len() - 1).is_empty(),
            "a hidden tier has no facets"
        );
    }
}
