//! The planning half of a redraw: [`build_planned_frame`], the only pipeline function
//! that calls the potentially multi-second [`live_update::plan_preview_limited`].
//!
//! Called by the desktop's plan worker and by the web app's main thread. The solve it runs
//! always finishes and is always the one drawn: the planner takes no clock and no budget.
//! It also builds the facet tables ([`FacetTables`]) of the planes it draws, so the render
//! side never builds a facet map.

use super::{
    request::{PlanJob, PlannedFrame},
    tables::FacetTables,
};
use crate::{facet_map::FacetMap, live_update, raster::SolidStyle};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{AlignedMasts, design::Design};
use std::sync::Arc;

/// Runs [`live_update::plan_preview_limited`] and builds the facet-level [`SolidStyle`].
///
/// The plan call is the expensive, potentially multi-second one. The style comes from its
/// result via [`FacetMap::overlay_flags`]: the finished solve with the selected tier marked.
///
/// The planes, the concave tools and the facet tables of the frame all come from the masts
/// of one solve: the plan's own, or for a plan that solved nothing the previous masts the
/// held-over stone is drawn from.
///
/// Does not decide `Unbounded` vs. closed, which needs a
/// [`crate::mesh_cache::MeshCache`]; [`super::render_request`] finishes that part.
#[must_use]
pub fn build_planned_frame(job: PlanJob) -> PlannedFrame {
    build_planned_frame_themed(job, false)
}

/// The viewport style for the theme.
///
/// With `high_contrast` set, the palette of [`SolidStyle::high_contrast`] on a copy of the
/// whole `style`: only the theme fields (the face and edge colors, the light, the overlay
/// colors and the marker color) change. The per-facet flags, the highlights, the labels,
/// the preform settings, the caption inset and every other field carry over. Otherwise
/// `style` unchanged.
///
/// Only the live viewports use this (the desktop's Solid view and Compare, the Android
/// viewport). The thumbnails, variants, history, rough plan and pose preview keep the
/// default style on purpose: they are content shown small or exported, not interface.
#[must_use]
pub fn restyle_for_theme(mut style: SolidStyle, high_contrast: bool) -> SolidStyle {
    if high_contrast {
        set_palette(&mut style, true);
    }
    style
}

/// Writes the theme fields of the theme's viewport style ([`SolidStyle::high_contrast`], else
/// [`SolidStyle::viewport`]) into `style` and leaves every other field as it is.
pub(super) fn set_palette(style: &mut SolidStyle, high_contrast: bool) {
    let theme = if high_contrast {
        SolidStyle::high_contrast()
    } else {
        SolidStyle::viewport()
    };
    style.base_color = theme.base_color;
    style.ambient = theme.ambient;
    style.diffuse = theme.diffuse;
    style.rim_strength = theme.rim_strength;
    style.edge_color = theme.edge_color;
    style.hatch_color = theme.hatch_color;
    style.selected_color = theme.selected_color;
    style.hover_color = theme.hover_color;
    style.selected_facet_color = theme.selected_facet_color;
    style.multi_selected_color = theme.multi_selected_color;
    style.provisional_color = theme.provisional_color;
    style.moved_color = theme.moved_color;
    style.marker_color = theme.marker_color;
}

/// [`build_planned_frame`] with the theme: `high_contrast` draws the frame's style with
/// [`SolidStyle::high_contrast`] (see [`restyle_for_theme`]). `false` is exactly
/// [`build_planned_frame`].
#[must_use]
pub fn build_planned_frame_themed(job: PlanJob, high_contrast: bool) -> PlannedFrame {
    build_planned_frame_with(job, high_contrast, &live_update::RealSolver)
}

/// [`build_planned_frame_themed`] with the solver given.
///
/// Production passes
/// [`live_update::RealSolver`]; a test passes a counting one and reads how many solves a plan
/// cost (one for an edit, none for a basis that is current).
#[must_use]
pub fn build_planned_frame_with(
    job: PlanJob,
    high_contrast: bool,
    solver: &dyn live_update::DirtySolver,
) -> PlannedFrame {
    let limit = job.cut_limit();
    let PlanJob {
        design,
        basis,
        camera,
        size,
        selected_tier,
        n_d,
        view_mode,
        view_serial,
        generation,
        tint_preform,
        enlarged_panel,
        cut_steps: _,
    } = job;
    let plan = live_update::plan_preview_limited(&design, basis.as_plan_basis(), solver, limit);
    // The masts the facet map is built from: the masts the plan's planes and tools were
    // drawn from, which for a plan that solved nothing (an unsolvable design, failed
    // tiers) are the previous masts the held-over stone comes from. The frame itself
    // carries no masts then (see `solved` below).
    let drawn = drawn_masts(plan.solved.as_deref(), basis.masts(), &design);
    // The planes of a partly cut stone are the finished stone's with the hidden tiers'
    // slices removed, so the facet ids must be counted the same way.
    let visible_tiers = live_update::limit_visible_tiers(&design, limit);
    // Masts that do not fit the design's tiers number no facet (an empty map), except at the
    // rough: the planner draws the preform alone there, which rests on no mast, so its map is
    // the preform's own planes.
    let facet_map = match AlignedMasts::new(&design, drawn.unwrap_or(&[])) {
        Some(masts) => {
            FacetMap::from_design_cut(&design, &masts, &plan.placements, visible_tiers.as_deref())
        }
        None if !limit.shows_a_tier() => FacetMap::for_rough(&design),
        None => FacetMap::default(),
    };
    // The planner draws the finished solve, with the selected tier marked, never a stale stone.
    let overlay = facet_map.overlay_flags(&design, n_d, selected_tier);
    let tables = Arc::new(FacetTables::from_map(&facet_map, &design, n_d));
    let unsolvable_status = plan.freshness.unsolvable_status();
    // No `MeshCache` here: the render step makes the `Unbounded` check. `style` stays
    // undimmed whatever that check finds.
    let style = restyle_for_theme(
        SolidStyle {
            flagged: overlay.flagged,
            selected: overlay.selected,
            preform_facets: facet_map.preform_facet_flags(),
            gear_teeth: design.meta.gear_teeth_abs(),
            tint_preform,
            ..SolidStyle::viewport()
        },
        high_contrast,
    );
    // A plan that solved nothing carries no masts (`plan.solved` is `None`, see
    // `live_update::plan_preview_limited`). The frame is stamped with the new generation, so
    // masts carried over from the previous solve would read as the solve of a design
    // they do not describe. A caller keeps its own cache when a frame brings no masts.
    PlannedFrame {
        design,
        preform_plane_count: facet_map.preform_plane_count(),
        planes: plan.planes,
        tools: plan.tools,
        placements: plan.placements,
        style,
        tables,
        solved: plan.solved,
        unsolvable_status,
        held_over: plan.held_over,
        camera,
        size,
        view_mode,
        view_serial,
        generation,
        enlarged_panel,
        visible_tiers,
        overlay: None,
    }
}

/// The masts a frame's facet map is built from: the plan's own `solved` masts, or, when the
/// plan solved nothing (an unsolvable design, failed tiers), the `previous` masts the
/// held-over stone is drawn from -- as long as they still line up with `design`'s tiers,
/// the same test [`live_update::plan_preview_limited`] applies before it draws the previous
/// planes. These are the masts [`live_update::PreviewPlan::planes`] and
/// [`live_update::PreviewPlan::tools`] were built from, whichever case it is.
fn drawn_masts<'a>(
    solved: Option<&'a [SolvedTier]>,
    previous: Option<&'a [SolvedTier]>,
    design: &Design,
) -> Option<&'a [SolvedTier]> {
    solved.or_else(|| previous.filter(|masts| masts.len() == design.tiers.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_update::CutLimit;
    use pleochroma::geometry::meet_solver::MeetConstraint;

    /// The groove (a pavilion tool, cut before every crown tier) is drawn together with the
    /// pavilion planes it cuts, and the crown dimple, cut after the crown tiers, only once
    /// the slider has passed them: the tools follow the same steps as the planes.
    #[test]
    fn concave_tools_follow_the_same_visible_tiers_as_the_planes() {
        let mut design = Design::concave_fixture();
        design.tiers.reverse();
        let solved = design.solve().expect("the fixture solves");
        let all = live_update::display_geometry(&design, &solved, CutLimit::Finished).tools;
        assert_eq!(all.len(), 12, "eight groove placements and four dimples");
        let mut previous = 0;
        for steps in 0..=design.preview_step_count() {
            let shown = live_update::display_geometry(&design, &solved, CutLimit::Steps(steps));
            assert!(
                shown.tools.len() >= previous,
                "step {steps}: a later step never removes a tool"
            );
            assert_eq!(shown.placements.len(), shown.tools.len());
            previous = shown.tools.len();
        }
        assert_eq!(previous, 12, "the last step draws every tool");
        let rough = live_update::display_geometry(&design, &solved, CutLimit::Steps(0));
        assert!(rough.tools.is_empty(), "the rough has no tools yet");
    }

    /// No solve, no tools: with no masts at all the frame draws the flat stone alone.
    #[test]
    fn no_masts_means_no_tools() {
        let design = Design::concave_fixture();
        let (tools, placements) = live_update::display_tools(&design, &[], CutLimit::Finished);
        assert!(tools.is_empty() && placements.is_empty());
    }

    /// The plan's own masts win; without them the previous masts stand in, but only
    /// while they line up with the design's tiers.
    #[test]
    fn a_plan_that_solved_nothing_draws_from_the_previous_masts() {
        let design = Design::concave_fixture();
        let own = design.solve().expect("the fixture solves");
        let previous = design.solve().expect("the fixture solves");

        let drawn = drawn_masts(Some(&own), Some(&previous[..1]), &design);
        assert!(
            drawn.is_some_and(|masts| std::ptr::eq(masts, own.as_slice())),
            "the plan's own solve wins"
        );
        let held_over = drawn_masts(None, Some(&previous), &design);
        assert!(held_over.is_some_and(|masts| std::ptr::eq(masts, previous.as_slice())));
        assert!(
            drawn_masts(None, Some(&previous[..1]), &design).is_none(),
            "a list left over from before a tier was added or removed draws nothing"
        );
        assert!(drawn_masts(None, None, &design).is_none());
    }

    /// An unsolvable frame still shows the previous stone, so it keeps that stone's
    /// concave tools (grooves, dimples and their hover entries). The frame carries no
    /// masts of its own.
    #[test]
    fn an_unsolvable_frame_keeps_the_concave_tools_of_the_stone_it_shows() {
        let fixture = Design::concave_fixture();
        let previous = fixture.solve().expect("the fixture solves");
        // The same design with no tier anchored: it does not solve.
        let mut broken = fixture.clone();
        for tier in &mut broken.tiers {
            tier.constraint = MeetConstraint::MeetExisting;
        }
        let tier_count = broken.tiers.len();
        let frame = build_planned_frame(crate::preview::tests::plan_job_for(
            Arc::new(broken),
            (0..tier_count).collect(),
            Some(previous),
            fixture.effective_refractive_index(),
        ));
        assert!(
            frame.unsolvable_status.is_some(),
            "the premise: the design does not solve"
        );
        assert!(
            frame.solved.is_none(),
            "an unsolvable frame carries no masts"
        );
        assert!(frame.held_over, "the held-over stone is dimmed");
        assert!(!frame.planes.is_empty(), "the held-over stone is drawn");
        assert_eq!(
            frame.tools.len(),
            12,
            "eight groove placements and four dimples stay with the stone"
        );
        assert_eq!(frame.placements.len(), frame.tools.len());
        assert_eq!(
            frame.tables.facet_count(),
            frame.planes.len() + frame.tools.len(),
            "the tables number the facets of the planes and tools that are drawn"
        );
    }

    /// The high-contrast flag swaps only the theme fields to `SolidStyle::high_contrast()`
    /// and keeps every other field of the whole style; off, the style is untouched.
    #[test]
    fn the_theme_flag_changes_only_the_theme_fields() {
        let planned = SolidStyle {
            flagged: vec![true, false],
            selected: vec![true, true],
            preform_facets: vec![true, true, true],
            gear_teeth: 96,
            tint_preform: false,
            hovered: Some(1),
            selected_facet: Some(0),
            multi_selected: vec![0, 1],
            facet_labels: vec!["a".to_string(), "b".to_string()],
            orientation_caption_bottom_inset: Some(40),
            preform_tint_color: [1, 2, 3],
            ..SolidStyle::viewport()
        };
        let default = restyle_for_theme(planned.clone(), false);
        assert_eq!(default.edge_color, SolidStyle::viewport().edge_color);
        assert_eq!(
            default.selected_color,
            SolidStyle::viewport().selected_color
        );

        let high = restyle_for_theme(planned, true);
        let expected = SolidStyle::high_contrast();
        assert_eq!(high.base_color, expected.base_color);
        assert_eq!(high.edge_color, expected.edge_color);
        assert_eq!(high.selected_color, expected.selected_color);
        assert_eq!(high.multi_selected_color, expected.multi_selected_color);
        assert_eq!(high.marker_color, expected.marker_color);
        assert_ne!(high.edge_color, SolidStyle::viewport().edge_color);
        assert_eq!(high.flagged, vec![true, false]);
        assert_eq!(high.selected, vec![true, true]);
        assert_eq!(high.preform_facets, vec![true, true, true]);
        assert_eq!(high.gear_teeth, 96);
        assert!(!high.tint_preform);
        // The fields the old copy dropped.
        assert_eq!(high.hovered, Some(1));
        assert_eq!(high.selected_facet, Some(0));
        assert_eq!(high.multi_selected, vec![0, 1]);
        assert_eq!(high.facet_labels, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(high.orientation_caption_bottom_inset, Some(40));
        assert_eq!(high.preform_tint_color, [1, 2, 3]);
    }
}
