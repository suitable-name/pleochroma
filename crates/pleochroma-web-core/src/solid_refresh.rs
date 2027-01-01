//! The Solid and Diagram views' refresh decisions without the window.
//!
//! They cover when a solve is asked for, when a design replacement makes the views forget
//! the stone they drew, and the frames' status through hover and orbit.
//!
//! The page's `views::refresh` decides between a replan, a reproject and an overlay pass;
//! what it needs from here is plain data, so it is tested natively.
//!
//! - **One edit, one solve.** A design too large to solve on the page's main thread keeps
//!   its last frame and asks for ONE solve per generation ([`SolveRequests::ask`]); the
//!   frames that follow it (hover, orbit, resize) never ask again, and a failed generation
//!   never asks. There is no follow-up solve behind a stale frame.
//! - **New, Open, Load.** The generation counter continues across a wholesale replacement,
//!   so the views compare a [`DesignEpoch`] and, when it moved, start from
//!   [`forget_design`]: a new pipeline with an empty mesh cache and no last closed stone.
//! - **High Contrast.** [`plan_for_theme`] plans a frame in the palette the page shows:
//!   with the flag the style is the desktop's high-contrast one, so the Solid and Diagram
//!   pictures follow the switch.

use pleochroma_solid::preview::{
    PlanJob, PlannedFrame, PreviewPipeline, build_planned_frame_themed,
};

/// The generations a solve was already asked for (once each): the guard that keeps a slow
/// edit at one solve.
#[derive(Debug, Default)]
pub struct SolveRequests {
    requested_for: Option<u64>,
}

impl SolveRequests {
    /// Whether to ask the app for a solve of `generation` now. `failed` says the solve of
    /// this generation already failed (asking again would fail again). Records the
    /// generation either way, so a second refresh at the same generation never asks.
    pub fn ask(&mut self, generation: u64, failed: bool) -> bool {
        let ask = !failed && self.requested_for != Some(generation);
        self.requested_for = Some(generation);
        ask
    }

    /// Forgets what was asked: a replaced design may reuse a generation number.
    pub const fn forget(&mut self) {
        self.requested_for = None;
    }
}

/// The count of wholesale design replacements the views have seen.
#[derive(Debug, Default)]
pub struct DesignEpoch {
    seen: u64,
}

impl DesignEpoch {
    /// Whether the app's epoch `now` differs from the one last seen (the design was
    /// replaced since the last frame). Takes `now` as the seen one.
    pub const fn replaced(&mut self, now: u64) -> bool {
        let moved = self.seen != now;
        self.seen = now;
        moved
    }
}

/// The page's bookkeeping of design replacements.
///
/// It holds the epoch the page last saw and the solves it
/// asked for. The page forwards to it, so a replacement cannot forget one without the other:
/// [`Self::observe`] starts over from a new pipeline and a forgotten request guard in one
/// step, and [`Self::ask`] is the page's only way to ask for a solve.
#[derive(Debug, Default)]
pub struct ReplacementTracker {
    epoch: DesignEpoch,
    requests: SolveRequests,
}

impl ReplacementTracker {
    /// Compares the app's epoch `now` with the one last seen. When the design was replaced,
    /// `pipeline` forgets the previous design ([`forget_design`]), the request guard is
    /// forgotten (the new design may reuse a generation number) and `true` is returned: the
    /// caller then drops the rest of what it kept of the old design.
    pub fn observe(&mut self, now: u64, pipeline: &mut PreviewPipeline) -> bool {
        let replaced = self.epoch.replaced(now);
        if replaced {
            self.requests.forget();
            forget_design(pipeline);
        }
        replaced
    }

    /// [`SolveRequests::forget`]: the solve asked for ended without an answer.
    pub const fn forget_requests(&mut self) {
        self.requests.forget();
    }

    /// [`SolveRequests::ask`] for the design in place.
    pub fn ask(&mut self, generation: u64, failed: bool) -> bool {
        self.requests.ask(generation, failed)
    }
}

/// Drops everything the pipeline remembers of the design drawn until now.
///
/// That is its mesh cache, its last closed stone, its planes and highlights. A design that
/// does not close then shows nothing of the previous design.
pub fn forget_design(pipeline: &mut PreviewPipeline) {
    *pipeline = PreviewPipeline::new();
}

/// Plans `job` for the palette the page shows.
///
/// With `high_contrast` the frame carries the desktop's high-contrast style
/// (`pleochroma_solid::raster::SolidStyle::high_contrast`, through
/// `pleochroma_solid::preview::build_planned_frame_themed`), as the desktop's Solid viewport
/// plans its own picture; without it the default palette.
///
/// The page's `views::refresh` plans the committed design and the Slice tool's provisional
/// tier through this, so the Solid and Diagram pictures follow the High Contrast switch.
#[must_use]
pub fn plan_for_theme(job: PlanJob, high_contrast: bool) -> PlannedFrame {
    build_planned_frame_themed(job, high_contrast)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
    use pleochroma_cut_core::{
        ConstraintTier, Design, DesignSolveError, FreshDesignSpec, MaterialSelection, PreformSpec,
        ScheduleMeta,
    };
    use pleochroma_editor::EditorSession;
    use pleochroma_solid::{
        live_update::{DirtySolver, is_pinned},
        preview::{
            CameraPose, FacetOverlay, PlanJob, PlannedFrame, RenderedFrame, ViewMode,
            camera::RESET_POSE,
            view::{ReplanBasis, ReplanInputs, plan_job, replan_basis},
        },
        raster::SolidStyle,
    };
    use std::{collections::BTreeSet, sync::Arc};

    const SIZE: (u32, u32) = (320, 200);

    fn template() -> Design {
        EditorSession::from_template(
            FreshDesignSpec {
                gear_teeth: 96,
                symmetry_order: 8,
                mirror: true,
                material: MaterialSelection::none(),
                preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
            },
            1,
        )
        .design
    }

    /// `design` after one edit of a crown tier's angle.
    fn edited(design: &Design) -> Design {
        let mut edited = design.clone();
        let crown = edited
            .tiers
            .iter()
            .position(|tier| tier.angle_deg > 20.0 && tier.angle_deg < 60.0)
            .expect("the template has a crown tier");
        edited.tiers[crown].angle_deg += 1.0;
        edited
    }

    /// Plans and draws `design` as `generation`, chaining from `last` (the design and masts
    /// of the previous frame) the way `views::refresh` does.
    fn draw(
        pipeline: &mut PreviewPipeline,
        design: &Design,
        generation: u64,
        last: Option<(&Design, &[SolvedTier])>,
    ) -> (RenderedFrame, Vec<SolvedTier>) {
        let solved = design.solve().expect("the template solves");
        let basis: ReplanBasis = replan_basis(design, Some(solved.as_slice()), last);
        let planned = PreviewPipeline::plan(plan_job(ReplanInputs {
            design: Arc::new(design.clone()),
            generation,
            basis,
            camera: RESET_POSE,
            size: SIZE,
            selected_tier: None,
            custom_materials: &[],
            view_mode: ViewMode::Solid,
            tint_preform: true,
            enlarged_panel: None,
            cut_steps: None,
        }));
        let frame = pipeline.render_planned(planned).expect("a frame");
        (frame, solved)
    }

    /// Counts the solves the page would ask for over a run of refreshes.
    fn solves_asked(requests: &mut SolveRequests, refreshes: &[(u64, bool)]) -> usize {
        refreshes
            .iter()
            .filter(|&&(generation, failed)| requests.ask(generation, failed))
            .count()
    }

    /// A slow edit costs exactly one solve. The old page scheduled one
    /// follow-up solve per generation after a stale frame, which solved again and stayed
    /// stale. Here the refreshes after the edit (the frame, a hover, an orbit, a resize)
    /// ask once; a failed generation never asks; the next edit asks once more.
    #[test]
    fn a_slow_edit_costs_exactly_one_solve() {
        let mut requests = SolveRequests::default();
        let edit = [(7, false), (7, false), (7, false), (7, false)];
        assert_eq!(solves_asked(&mut requests, &edit), 1);

        let failed = [(8, true), (8, true)];
        assert_eq!(
            solves_asked(&mut requests, &failed),
            0,
            "a failed solve is not retried"
        );

        let next = [(9, false), (9, false)];
        assert_eq!(
            solves_asked(&mut requests, &next),
            1,
            "the next edit asks once"
        );
    }

    /// A replaced design may reuse a generation number; the guard is forgotten with it.
    #[test]
    fn a_forgotten_request_is_asked_again() {
        let mut requests = SolveRequests::default();
        assert!(requests.ask(3, false));
        assert!(!requests.ask(3, false));
        requests.forget();
        assert!(requests.ask(3, false));
    }

    /// One anchored tier and one free tier.
    fn free_design() -> Design {
        let tier = |name: &str, angle_deg: f64, constraint: MeetConstraint| ConstraintTier {
            angle_deg,
            name: name.to_string(),
            indices: vec![0.0],
            constraint,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        };
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta {
                gear_teeth: 96,
                symmetry_order: 8,
                refractive_index: 1.54,
                ..ScheduleMeta::default()
            },
            vec![
                tier("C1", 30.0, MeetConstraint::ScaleReference(0.6)),
                tier("C2", 40.0, MeetConstraint::MeetExisting),
            ],
        )
    }

    /// Counts the solves the planner asks for (through [`PreviewPipeline::plan_with`]) and
    /// answers them for real.
    #[derive(Default)]
    struct CountingSolver {
        solves: std::cell::Cell<u32>,
    }

    impl DirtySolver for CountingSolver {
        fn solve(&self, design: &Design) -> Result<Vec<SolvedTier>, DesignSolveError> {
            self.solves.set(self.solves.get() + 1);
            design.solve()
        }

        fn resolve_dirty(
            &self,
            design: &Design,
            previous: &[SolvedTier],
            dirty: &BTreeSet<usize>,
        ) -> Result<Vec<SolvedTier>, DesignSolveError> {
            self.solves.set(self.solves.get() + 1);
            design.resolve_dirty(previous, dirty)
        }
    }

    /// A planned frame of `design` on `basis`, the planner asking `solver`.
    fn plan_on(design: &Design, basis: ReplanBasis, solver: &CountingSolver) -> PlannedFrame {
        PreviewPipeline::plan_with(
            plan_job(ReplanInputs {
                design: Arc::new(design.clone()),
                generation: 2,
                basis,
                camera: RESET_POSE,
                size: SIZE,
                selected_tier: None,
                custom_materials: &[],
                view_mode: ViewMode::Solid,
                tint_preform: true,
                enlarged_panel: None,
                cut_steps: None,
            }),
            solver,
        )
    }

    /// One slow edit is one solve through the planner's seam; the redraws after it (an
    /// orbit, a hover) are pipeline calls that plan nothing, and a tier click replans on the
    /// masts of the edit, which cost none.
    ///
    /// Fails when the edit's plan solves twice or not at all (a counting solver that is not
    /// reached), when a redraw asks the solver, or when a tier click does.
    #[test]
    fn one_slow_edit_is_one_counted_solve_and_a_redraw_or_a_tier_click_is_none() {
        let solver = CountingSolver::default();
        let mut pipeline = PreviewPipeline::new();
        // A design with a free tier: the template's tiers are all pinned, and a pinned design
        // plans without any solver call.
        let first = free_design();
        assert!(!is_pinned(&first), "the premise: planning needs a solve");
        let (_, masts) = draw(&mut pipeline, &first, 1, None);
        let mut second = first.clone();
        second.tiers[1].angle_deg += 1.0;

        let basis = replan_basis(&second, None, Some((&first, masts.as_slice())));
        assert!(
            matches!(basis, ReplanBasis::Chain { .. }),
            "a tier edit chains"
        );
        let planned = plan_on(&second, basis, &solver);
        let edit = pipeline.render_planned(planned).expect("the edit's frame");
        assert_eq!(solver.solves.get(), 1, "the edit's own solve");

        let orbited = CameraPose {
            yaw: RESET_POSE.yaw + 0.5,
            ..RESET_POSE
        };
        let gear = (second.meta.gear_teeth_abs(), second.meta.gear_index_offset);
        assert!(
            pipeline
                .reproject(orbited, SIZE, ViewMode::Solid, Some(gear))
                .is_some()
        );
        assert!(
            pipeline
                .update_overlay(FacetOverlay {
                    hovered: Some(0),
                    numbering: Some(edit.tables.numbering()),
                    ..FacetOverlay::default()
                })
                .is_some()
        );
        assert_eq!(solver.solves.get(), 1, "an orbit and a hover plan nothing");

        // The tier click: the same design, the masts of the edit.
        let edit_masts = second.solve().expect("the edit solves");
        let click = replan_basis(&second, Some(edit_masts.as_slice()), None);
        assert!(matches!(click, ReplanBasis::Current { .. }));
        let planned = plan_on(&second, click, &solver);
        assert!(planned.solved.is_some(), "the masts are drawn");
        assert_eq!(solver.solves.get(), 1, "a tier click solves nothing");
    }

    /// The status and the held-over flag of a planned frame stay on every
    /// frame drawn after it, through an orbit (reproject) and a hover (overlay), not only in
    /// the replan path.
    #[test]
    fn the_status_stays_through_orbit_and_hover() {
        let mut pipeline = PreviewPipeline::new();
        let first = template();
        let (_, masts) = draw(&mut pipeline, &first, 1, None);
        let second = edited(&first);
        let (planned, _) = draw(&mut pipeline, &second, 2, Some((&first, masts.as_slice())));

        let orbited = CameraPose {
            yaw: RESET_POSE.yaw + 0.5,
            ..RESET_POSE
        };
        let gear = (second.meta.gear_teeth_abs(), second.meta.gear_index_offset);
        let orbit = pipeline
            .reproject(orbited, SIZE, ViewMode::Solid, Some(gear))
            .expect("the orbit's frame");
        assert_eq!(
            orbit.status, planned.status,
            "the status stays through an orbit"
        );
        assert_eq!(orbit.held_over, planned.held_over);

        let hover = pipeline
            .update_overlay(FacetOverlay {
                hovered: Some(0),
                numbering: Some(orbit.tables.numbering()),
                ..FacetOverlay::default()
            })
            .expect("the hover's frame");
        assert_eq!(
            hover.status, planned.status,
            "the status stays through a hover"
        );
        assert_eq!(hover.held_over, planned.held_over);
    }

    /// After New or Load the previous design's stone is gone. Before the reset the
    /// pipeline reprojects (draws) the old stone; after [`forget_design`] it has nothing to
    /// draw until the new design is planned, so no frame of the previous design can appear.
    #[test]
    fn a_replaced_design_leaves_nothing_of_the_previous_one() {
        let mut pipeline = PreviewPipeline::new();
        let design = template();
        draw(&mut pipeline, &design, 1, None);
        assert!(pipeline.memory().has_stone());
        let gear = (design.meta.gear_teeth_abs(), design.meta.gear_index_offset);
        assert!(
            pipeline
                .reproject(RESET_POSE, SIZE, ViewMode::Solid, Some(gear))
                .is_some(),
            "the old stone is drawable"
        );

        forget_design(&mut pipeline);
        assert!(!pipeline.memory().has_stone(), "the stone is forgotten");
        assert!(
            pipeline
                .reproject(RESET_POSE, SIZE, ViewMode::Solid, Some(gear))
                .is_none(),
            "no frame of the previous design can be drawn"
        );
    }

    /// Two tiers that meet nothing: the design does not solve.
    fn unsolvable() -> Design {
        let tier = |name: &str, angle_deg: f64| ConstraintTier {
            angle_deg,
            name: name.to_string(),
            indices: vec![0.0],
            constraint: MeetConstraint::MeetExisting,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        };
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta {
                gear_teeth: 96,
                symmetry_order: 8,
                refractive_index: 1.54,
                ..ScheduleMeta::default()
            },
            vec![tier("C1", 30.0), tier("C2", 40.0)],
        )
    }

    /// An edit the solver refuses holds the last stone over with the solver's sentence;
    /// the orbit and the hover keep both, and the next solvable edit clears both. Unlike the
    /// solvable edit of the test above, the status here is not empty, so an orbit or a hover
    /// that drops it fails the comparison. Fails when `reproject` or `update_overlay` drops the
    /// status or the held-over flag, or when a solvable plan keeps them.
    #[test]
    fn the_status_of_an_unsolvable_edit_stays_through_orbit_and_hover_and_then_clears() {
        let mut pipeline = PreviewPipeline::new();
        let first = template();
        let (_, masts) = draw(&mut pipeline, &first, 1, None);
        let bad = unsolvable();
        let planned = PreviewPipeline::plan(plan_job(ReplanInputs {
            design: Arc::new(bad.clone()),
            generation: 2,
            basis: replan_basis(&bad, None, Some((&first, masts.as_slice()))),
            camera: RESET_POSE,
            size: SIZE,
            selected_tier: None,
            custom_materials: &[],
            view_mode: ViewMode::Solid,
            tint_preform: true,
            enlarged_panel: None,
            cut_steps: None,
        }));
        let failed = pipeline.render_planned(planned).expect("the edit lands");
        assert!(failed.held_over, "the stone is held over");
        assert!(!failed.status.is_empty(), "and says why");

        let orbited = CameraPose {
            yaw: RESET_POSE.yaw + 0.5,
            ..RESET_POSE
        };
        let gear = (first.meta.gear_teeth_abs(), first.meta.gear_index_offset);
        let orbit = pipeline
            .reproject(orbited, SIZE, ViewMode::Solid, Some(gear))
            .expect("the orbit's frame");
        assert_eq!(orbit.status, failed.status);
        assert!(orbit.held_over);
        let hover = pipeline
            .update_overlay(FacetOverlay {
                hovered: Some(0),
                numbering: Some(orbit.tables.numbering()),
                ..FacetOverlay::default()
            })
            .expect("the hover's frame");
        assert_eq!(hover.status, failed.status);
        assert!(hover.held_over);

        let (next, _) = draw(&mut pipeline, &first, 3, None);
        assert!(next.status.is_empty() && !next.held_over, "it clears");
    }

    /// New, Open or Load through the page's tracker: the replaced design's stone is gone from
    /// the pipeline and its solve is asked for again at a reused generation number. Fails when
    /// `observe` stops forgetting the pipeline or the request guard.
    #[test]
    fn a_replacement_forgets_the_stone_and_the_solve_requests_together() {
        let mut tracker = ReplacementTracker::default();
        let mut pipeline = PreviewPipeline::new();
        assert!(!tracker.observe(0, &mut pipeline), "nothing replaced yet");
        let design = template();
        draw(&mut pipeline, &design, 3, None);
        assert!(tracker.ask(3, false));
        assert!(!tracker.ask(3, false), "one solve per generation");
        assert!(!tracker.observe(0, &mut pipeline));
        assert!(pipeline.memory().has_stone(), "an edit keeps the stone");

        assert!(tracker.observe(1, &mut pipeline), "the epoch moved");
        assert!(!pipeline.memory().has_stone(), "the old stone is gone");
        assert!(tracker.ask(3, false), "the reused generation asks again");
        assert!(!tracker.observe(1, &mut pipeline), "reported once");
    }

    /// The epoch reports a replacement once.
    #[test]
    fn the_design_epoch_reports_each_replacement_once() {
        let mut epoch = DesignEpoch::default();
        assert!(!epoch.replaced(0));
        assert!(epoch.replaced(1));
        assert!(!epoch.replaced(1));
        assert!(epoch.replaced(2));
    }

    /// A Solid job of `design` at the test's size, from a full solve.
    fn solid_job(design: &Design) -> PlanJob {
        plan_job(ReplanInputs {
            design: Arc::new(design.clone()),
            generation: 1,
            basis: ReplanBasis::FullSolve,
            camera: RESET_POSE,
            size: SIZE,
            selected_tier: None,
            custom_materials: &[],
            view_mode: ViewMode::Solid,
            tint_preform: true,
            enlarged_panel: None,
            cut_steps: None,
        })
    }

    /// The theme fields of `style` that the High Contrast setting changes, in `THEME_FIELDS`
    /// order.
    fn theme_fields(style: &SolidStyle) -> [[u8; 3]; 10] {
        [
            style.base_color,
            style.edge_color,
            style.hatch_color,
            style.selected_color,
            style.hover_color,
            style.selected_facet_color,
            style.multi_selected_color,
            style.provisional_color,
            style.moved_color,
            style.marker_color,
        ]
    }

    /// The names of [`theme_fields`], in its order.
    const THEME_FIELDS: [&str; 10] = [
        "base color",
        "edge color",
        "hatch color",
        "selected color",
        "hover color",
        "selected facet color",
        "multi-selected color",
        "provisional color",
        "moved color",
        "marker color",
    ];

    /// The browser's Solid picture follows the theme: a plan made through [`plan_for_theme`]
    /// for high contrast carries the desktop's high-contrast style (the fields
    /// `SolidStyle::high_contrast` sets, as `build_planned_frame_themed` gives them), and
    /// differs from the plain plan in every one of them; the plain plan keeps the default
    /// palette. Fails when `plan_for_theme` ignores the flag or the browser passes none.
    #[test]
    fn a_high_contrast_web_plan_matches_the_desktop_theme() {
        let design = template();
        let themed = plan_for_theme(solid_job(&design), true);
        let desktop = build_planned_frame_themed(solid_job(&design), true);
        let plain = plan_for_theme(solid_job(&design), false);
        let themed = theme_fields(&themed.style);
        let desktop = theme_fields(&desktop.style);
        let plain = theme_fields(&plain.style);
        let reference = theme_fields(&SolidStyle::high_contrast());
        let cases = THEME_FIELDS
            .iter()
            .zip(&themed)
            .zip(reference.iter().zip(&plain).zip(&desktop));
        for ((name, &got), ((&expected, &plain_value), &desktop_value)) in cases {
            assert_eq!(
                got, expected,
                "the themed plan's {name} is the high-contrast one"
            );
            assert_ne!(
                got, plain_value,
                "the themed plan's {name} differs from the plain plan"
            );
            assert_eq!(
                got, desktop_value,
                "the browser's plan has the desktop's {name}"
            );
        }
        assert_eq!(
            plain[1],
            SolidStyle::viewport().edge_color,
            "the plain plan keeps the default palette"
        );
    }
}
