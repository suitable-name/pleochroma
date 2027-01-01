//! The Cut slider: where it stands, what it shows and what it is called.
//!
//! The slider walks a design's cutting steps ([`Design::preview_steps`]): position `0`
//! is the rough (the preform alone, whatever its shape: block, cylinder or a planned
//! piece), position `k` the stone after the first `k` steps,
//! and the last position the finished design. Flat and concave tiers each count as one
//! step, in the order the cutting sheet lists them for every design
//! ([`Design::cutting_order`]: the pavilion and girdle tiers, the crown, the table last).
//!
//! `SolidPreviewModel.tier_cutoff` is the one source of truth, in these terms:
//! [`MODEL_FINISHED`] (`-1`) for the finished design, [`MODEL_ROUGH`] (`-2`) for the
//! rough, and `n >= 0` for the stone after steps `0..=n` -- the first `n + 1` steps of the
//! cutting order, which the Slice tool reads. [`CutPosition`] decodes it;
//! everything else here is derived from the position and the design, so the label, the
//! slider handle, the planner and every full redraw cannot disagree.
//!
//! [`CutPosition`], [`cut_label`], [`MODEL_FINISHED`] and [`MODEL_ROUGH`] live in
//! `pleochroma_solid::cut_position`, shared with the web app, and are re-exported here.
//! The decisions that need the solver are pure functions here ([`cut_geometry`]); the
//! few functions that touch the window ([`sync_model`], [`current_steps`],
//! [`reset_to_finished`], [`place`]) only read and write the model; [`move_and_replan`] also
//! asks for the redraw. A move by the program goes through these two, so no lesson takes it
//! for a move by the cutter.

use crate::{MainWindow, SolidPreviewModel};
use pleochroma::geometry::{GpuFacetPlane, meet_solver::SolvedTier};
use pleochroma_cut_core::{
    Design,
    design::{DesignTierCodes, TierRef},
};
pub use pleochroma_solid::cut_position::{CutPosition, MODEL_FINISHED, MODEL_ROUGH, cut_label};
use pleochroma_solid::{
    live_update::{CutLimit, display_geometry},
    preview::StoneGeometryBuf,
};
use slint::ComponentHandle;

/// The geometry every full-plane redraw path draws for `design` at `steps` cutting steps.
///
/// `None` is the finished design. The result holds the planes, the concave tools cut into
/// them and the `(tier, placement)` of each tool. This is the one place the Cut slider is
/// applied outside the planner, so the background-solve push, the full refresh and the
/// optimise ghost agree with it, and the path tracer receives the same planes as the
/// solid raster.
///
/// `solved` is the design's own mast list, or `None` to solve it here (an unsolvable
/// design then draws nothing, except the rough, which needs no masts). Never panics: a
/// mast list that does not fit the design draws nothing.
///
/// `None` runs `Design::solve` on the calling thread, which takes seconds for a large
/// design: never pass it from the UI thread. Use [`cut_geometry_no_solve`] there.
#[must_use]
pub fn cut_geometry(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    steps: Option<usize>,
) -> StoneGeometryBuf {
    let own = if solved.is_none() {
        design.solve().unwrap_or_default()
    } else {
        Vec::new()
    };
    let masts = solved.unwrap_or(&own);
    let limit = steps.map_or(CutLimit::Finished, CutLimit::Steps);
    let geometry = display_geometry(design, masts, limit);
    // Empty at once for a design without frosting; otherwise the frosted planes among the
    // ones drawn (the Cut slider's partial stones included).
    let frosted = design.frosted_planes_in(masts, &geometry.planes);
    StoneGeometryBuf {
        planes: stone_planes(&geometry.planes),
        tools: geometry.tools,
        placements: geometry.placements,
        frosted,
        // The rough's own planes lead every arrangement the design draws (finished or cut
        // back), and the mesh is built with that count so a cut in a preform wall owns it.
        preform_plane_count: design.preform.plane_count(),
    }
}

/// The half-spaces as tracer planes, all or none.
///
/// A design whose planes the typed entry refuses draws no stone, like an unsolvable one, never a
/// plane with a NaN normal; the refusal is logged with the first refused plane, so the empty
/// stone is not silent.
fn stone_planes(halfspaces: &[(glam::DVec3, f64)]) -> Vec<GpuFacetPlane> {
    GpuFacetPlane::try_from_halfspaces_f64(halfspaces).unwrap_or_else(|error| {
        tracing::warn!("The stone is not drawn: a cutting plane is refused ({error})");
        Vec::new()
    })
}

/// [`cut_geometry`] for a caller on the UI thread: it never solves.
///
/// `solved` is the mast list the caller already holds, and `None` means the design does
/// not solve (the caller's own solve failed). Retrying that failed solve here would only
/// fail again, on the UI thread, so the stone is drawn as for an empty mast list: nothing,
/// except the rough, which needs no masts.
#[must_use]
pub fn cut_geometry_no_solve(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    steps: Option<usize>,
) -> StoneGeometryBuf {
    cut_geometry(design, Some(solved.unwrap_or(&[])), steps)
}

/// How many more 16 ms ticks a Cut slider replan waits for the editor state to be free.
///
/// About 130 ms in all, then it gives up. A longer-lived writer (a blocking file dialog
/// that pumps the event loop) submits its own replan on its way out, and that replan
/// reads the slider fresh.
pub const REPLAN_RETRIES: u8 = 8;

/// The retries left after one more failed attempt, or `None` when they are used up.
#[must_use]
pub const fn retries_after_busy(retries_left: u8) -> Option<u8> {
    retries_left.checked_sub(1)
}

/// The stone to push when a redraw arrives with the finished stone in hand.
///
/// That is `finished` -- built for the whole design -- unless the slider has the design cut
/// back to `steps`, when it is the stone at that cut, so the cut survives the background
/// solve's result. With no cut the stone passes through untouched.
///
/// Runs on the UI thread, so it never solves: `solved` is `None` only when the solve that
/// produced `finished` failed (see [`cut_geometry_no_solve`]).
#[must_use]
pub fn stone_at_cut(
    finished: StoneGeometryBuf,
    design: &Design,
    solved: Option<&[SolvedTier]>,
    steps: Option<usize>,
) -> StoneGeometryBuf {
    steps.map_or(finished, |steps| {
        cut_geometry_no_solve(design, solved, Some(steps))
    })
}

/// The cut the viewport is showing for `design` right now; `None` is the finished design.
///
/// Reads the model without changing it, so it is safe on any redraw path, including the
/// Slice tool's provisional replans (whose design has one extra tier).
#[must_use]
pub fn current_steps(ui: &MainWindow, design: &Design) -> Option<usize> {
    let cutoff = ui.global::<SolidPreviewModel>().get_tier_cutoff();
    CutPosition::from_model(cutoff, design.preview_step_count()).steps()
}

/// Writes the model's slider fields for `design` and returns the position they show: the
/// number of steps (the slider's maximum), the slider handle, the label, and a cutoff that
/// no longer fits (a tier was removed) normalised back to finished. Setting a property to
/// the value it already has changes nothing, so this is cheap to call on every replan.
fn publish(ui: &MainWindow, design: &Design) -> CutPosition {
    let model = ui.global::<SolidPreviewModel>();
    let step_count = design.preview_step_count();
    let position = CutPosition::from_model(model.get_tier_cutoff(), step_count);
    model.set_cut_step_count(i32::try_from(step_count).unwrap_or(i32::MAX));
    model.set_tier_cutoff(position.to_model());
    model.set_cut_position(position.slider_value(step_count));
    model.set_cut_label(cut_label(design, position).into());
    publish_step_names(&model, design);
    position
}

/// The code of each cutting step ("P1", "C3"), read from the codes of the whole design.
fn step_codes(codes: &DesignTierCodes, steps: &[TierRef]) -> Vec<String> {
    steps
        .iter()
        .map(|&step| {
            let label = match step {
                TierRef::Flat(index) => codes.flat.get(index),
                TierRef::Concave(index) => codes.concave.get(index),
            };
            label.map_or_default(|label| label.code.clone())
        })
        .collect()
}

/// Writes `SolidPreviewModel.cut_step_names`, leaving the model alone when nothing changed.
fn publish_step_names(model: &SolidPreviewModel<'_>, design: &Design) {
    use slint::Model;
    let names = step_codes(&design.tier_codes(), &design.preview_steps());
    let current = model.get_cut_step_names();
    let same = current.row_count() == names.len()
        && names.iter().enumerate().all(|(row, name)| {
            current
                .row_data(row)
                .is_some_and(|have| have.as_str() == name)
        });
    if !same {
        let rows: Vec<slint::SharedString> =
            names.iter().map(|name| name.as_str().into()).collect();
        model.set_cut_step_names(slint::ModelRc::new(slint::VecModel::from(rows)));
    }
}

/// Brings the model's slider fields in line with `design` (see [`publish`]) and returns
/// the cut to draw. Called for every replan of the committed design.
#[must_use]
pub fn sync_model(ui: &MainWindow, design: &Design) -> Option<usize> {
    publish(ui, design).steps()
}

/// Puts the slider back to the finished design and refreshes the label for `design`: a
/// new, opened or loaded design starts uncut, and the label and the view must agree.
pub fn reset_to_finished(ui: &MainWindow, design: &Design) {
    ui.global::<SolidPreviewModel>()
        .set_tier_cutoff(MODEL_FINISHED);
    publish(ui, design);
}

/// Puts the Cut slider on `cutoff` for the program and returns whether it moved. It asks for no
/// redraw: the caller submits its own replan or uses [`move_and_replan`].
#[must_use]
pub fn place(ui: &MainWindow, cutoff: i32) -> bool {
    let model = ui.global::<SolidPreviewModel>();
    if model.get_tier_cutoff() == cutoff {
        return false;
    }
    let steps = usize::try_from(model.get_cut_step_count()).unwrap_or(0);
    model.set_tier_cutoff(cutoff);
    model.set_cut_position(CutPosition::from_model(cutoff, steps).slider_value(steps));
    true
}

/// [`place`], and a replan when the slider moved.
pub fn move_and_replan(ui: &MainWindow, cutoff: i32) {
    if place(ui, cutoff) {
        ui.global::<SolidPreviewModel>().invoke_tier_cutoff_moved();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};
    use pleochroma_solid::cut_position::step_name;
    use slint::Model;

    fn round_brilliant() -> Design {
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        )
    }

    #[test]
    fn the_rough_geometry_is_the_preform_alone_with_or_without_masts() {
        let design = round_brilliant();
        let preform = design.preform.planes().len();
        let solved = design.solve().expect("every tier is pinned");
        assert_eq!(
            cut_geometry(&design, Some(&solved), Some(0)).planes.len(),
            preform
        );
        assert_eq!(cut_geometry(&design, None, Some(0)).planes.len(), preform);
        assert_eq!(
            cut_geometry(&design, Some(&[]), Some(0)).planes.len(),
            preform
        );
    }

    /// The Cut slider's stone converts through the typed all-or-none entry,
    /// so a fixture's planes all arrive with a finite unit normal.
    #[test]
    fn the_cut_geometry_planes_are_all_valid() {
        let design = round_brilliant();
        let solved = design.solve().expect("every tier is pinned");
        let planes = cut_geometry(&design, Some(&solved), None).planes;
        assert_ne!(planes.len(), 0);
        for plane in &planes {
            let normal = glam::Vec3::from_array(plane.normal);
            assert!(
                normal.is_finite() && (normal.length() - 1.0).abs() < 1e-5,
                "{plane:?}"
            );
        }
    }

    /// A refused plane leaves no stone at all (never a partial one), and a
    /// valid arrangement converts whole.
    #[test]
    fn a_refused_plane_draws_no_stone() {
        let good = (glam::DVec3::Y, 0.5);
        assert_eq!(stone_planes(&[good, good]).len(), 2);
        assert_eq!(stone_planes(&[good, (glam::DVec3::ZERO, 1.0)]).len(), 0);
        assert_eq!(stone_planes(&[(glam::DVec3::Y, f64::NAN)]).len(), 0);
    }

    #[test]
    fn the_finished_geometry_matches_the_uncut_conversion() {
        let design = round_brilliant();
        let solved = design.solve().expect("every tier is pinned");
        let expected =
            pleochroma_editor::solve_policy::design_to_gpu_planes_from_solved(&design, &solved);
        let finished = cut_geometry(&design, Some(&solved), None);
        assert_eq!(finished.planes, expected);
        assert!(finished.tools.is_empty() && finished.placements.is_empty());
        assert_eq!(
            cut_geometry(&design, None, None).planes,
            expected,
            "without masts the design is solved here"
        );
    }

    #[test]
    fn a_cut_geometry_grows_one_tier_at_a_time() {
        let design = round_brilliant();
        let solved = design.solve().expect("every tier is pinned");
        let mut previous = cut_geometry(&design, Some(&solved), Some(0)).planes.len();
        for steps in 1..=design.preview_step_count() {
            let now = cut_geometry(&design, Some(&solved), Some(steps))
                .planes
                .len();
            assert!(now >= previous, "step {steps}");
            previous = now;
        }
        assert_eq!(
            previous,
            cut_geometry(&design, Some(&solved), None).planes.len()
        );
    }

    #[test]
    fn an_unsolvable_design_draws_nothing_but_its_rough() {
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            vec![ConstraintTier {
                angle_deg: 30.0,
                name: "C1".to_string(),
                indices: vec![0.0],
                constraint: pleochroma::geometry::meet_solver::MeetConstraint::MeetExisting,
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            }],
        );
        assert!(
            cut_geometry(&design, None, None).planes.is_empty(),
            "an unsolvable design has no finished stone"
        );
        assert!(
            cut_geometry(&design, None, Some(1)).planes.is_empty(),
            "nor one cut back after a step"
        );
        assert_eq!(
            cut_geometry(&design, None, Some(0)).planes.len(),
            design.preform.planes().len()
        );
    }

    /// The UI-thread form never solves: with masts it is `cut_geometry`, and without masts
    /// (a design whose solve failed) the stone is the rough and nothing else.
    #[test]
    fn the_no_solve_form_draws_the_rough_for_a_design_without_masts() {
        let design = round_brilliant();
        let solved = design.solve().expect("every tier is pinned");
        for steps in [None, Some(0), Some(3)] {
            assert_eq!(
                cut_geometry_no_solve(&design, Some(&solved), steps),
                cut_geometry(&design, Some(&solved), steps),
                "with masts, cut {steps:?}"
            );
        }
        // The same design, but the caller holds no masts: `cut_geometry(.., None, ..)` would
        // solve it here and draw the whole stone, which is exactly what this must not do.
        assert!(
            !cut_geometry(&design, None, None).planes.is_empty(),
            "the solving form draws the whole stone"
        );
        assert!(
            cut_geometry_no_solve(&design, None, None).planes.is_empty(),
            "no masts, no stone"
        );
        assert!(
            cut_geometry_no_solve(&design, None, Some(3))
                .planes
                .is_empty(),
            "nor one cut back to step 3"
        );
        assert_eq!(
            cut_geometry_no_solve(&design, None, Some(0)).planes.len(),
            design.preform.planes().len()
        );
    }

    /// A background solve arrives with the finished stone: with no cut it is pushed as it
    /// is, with a cut the truncated stone replaces it, so the finished stone never
    /// overwrites a cut.
    #[test]
    fn a_background_solves_stone_is_cut_back_only_when_the_slider_is() {
        let design = round_brilliant();
        let solved = design.solve().expect("every tier is pinned");
        let finished = cut_geometry(&design, Some(&solved), None);
        let untouched = stone_at_cut(finished.clone(), &design, Some(&solved), None);
        assert_eq!(untouched, finished);

        let cut = stone_at_cut(finished.clone(), &design, Some(&solved), Some(3));
        assert!(cut.planes.len() < finished.planes.len());
        assert_eq!(cut, cut_geometry(&design, Some(&solved), Some(3)));

        let rough = stone_at_cut(finished, &design, Some(&solved), Some(0));
        assert_eq!(rough.planes.len(), design.preform.planes().len());
    }

    #[test]
    fn a_busy_editor_is_retried_a_bounded_number_of_times() {
        let mut left = REPLAN_RETRIES;
        let mut retries = 0;
        while let Some(next) = retries_after_busy(left) {
            left = next;
            retries += 1;
        }
        assert_eq!(retries, REPLAN_RETRIES);
        assert_eq!(retries_after_busy(0), None);
        assert_eq!(retries_after_busy(1), Some(0));
    }

    /// The code on the tick of `step`.
    fn code_of(design: &Design, step: TierRef) -> String {
        let steps = design.preview_steps();
        let codes = step_codes(&design.tier_codes(), &steps);
        let at = steps
            .iter()
            .position(|&have| have == step)
            .expect("the design has the step");
        codes[at].clone()
    }

    #[test]
    fn a_tick_shows_the_code_and_not_the_name() {
        let mut renamed = round_brilliant();
        let index = renamed
            .tier_codes()
            .flat
            .iter()
            .position(|label| label.code == "P1")
            .expect("the round brilliant has a P1");
        renamed.tiers[index].name = "P1-Main".to_string();
        assert_eq!(code_of(&renamed, TierRef::Flat(index)), "P1");

        let design = round_brilliant();
        let steps = design.preview_steps();
        let codes = step_codes(&design.tier_codes(), &steps);
        assert_eq!(codes.len(), steps.len());
        for (code, &step) in codes.iter().zip(&steps) {
            let name = step_name(&design, step);
            assert_eq!(Some(code.as_str()), name.split_whitespace().next());
        }
        // The first stored tier of the round brilliant is its table.
        assert_eq!(code_of(&design, TierRef::Flat(0)), "T");

        let concave = Design::concave_fixture();
        assert_eq!(
            code_of(&concave, TierRef::Concave(0)),
            concave.tier_codes().concave[0].code
        );
    }

    #[test]
    fn the_codes_are_read_from_the_list_they_are_given() {
        let mut codes = round_brilliant().tier_codes();
        codes.flat[0].code = "X1".to_string();
        codes.flat[1].code = "X2".to_string();
        let steps = [
            TierRef::Flat(1),
            TierRef::Flat(0),
            TierRef::Flat(99),
            TierRef::Concave(99),
        ];
        assert_eq!(step_codes(&codes, &steps), ["X2", "X1", "", ""]);
        assert_eq!(step_codes(&codes, &[]), Vec::<String>::new());
    }

    #[test]
    fn the_labels_are_written_only_when_they_change() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            let model = ui.global::<SolidPreviewModel>();
            let design = round_brilliant();
            let _ = sync_model(&ui, &design);
            let before = model.get_cut_step_names();
            let _ = sync_model(&ui, &design);
            assert!(
                before == model.get_cut_step_names(),
                "the same names keep the model"
            );

            let mut more = round_brilliant();
            let extra = more.tiers[1].clone();
            more.tiers.push(extra);
            let _ = sync_model(&ui, &more);
            assert_eq!(
                model.get_cut_step_names().row_count(),
                before.row_count() + 1
            );

            let other: Vec<slint::SharedString> =
                vec!["X".into(); model.get_cut_step_names().row_count()];
            model.set_cut_step_names(slint::ModelRc::new(slint::VecModel::from(other)));
            let _ = sync_model(&ui, &more);
            let shown: Vec<String> = model
                .get_cut_step_names()
                .iter()
                .map(|name| name.to_string())
                .collect();
            assert_eq!(
                shown,
                step_codes(&more.tier_codes(), &more.preview_steps())
            );
        });
    }

    #[test]
    fn the_program_moves_the_cut_slider_as_one_value() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            let model = ui.global::<SolidPreviewModel>();
            model.set_cut_step_count(8);
            model.set_tier_cutoff(-1);
            model.set_cut_position(8.0);
            let (moved, changed) = (Calls::<()>::default(), Calls::<()>::default());
            let sink = moved.sink();
            model.on_tier_cutoff_moved(move || sink(()));
            let sink = changed.sink();
            model.on_tier_cutoff_changed(move || sink(()));

            for (cutoff, returned, after, handle) in [
                (2, true, 2, 3.0_f32),
                (2, false, 2, 3.0),
                (-2, true, -2, 0.0),
                (-1, true, -1, 8.0),
            ] {
                assert_eq!(place(&ui, cutoff), returned, "cutoff {cutoff}");
                assert_eq!(model.get_tier_cutoff(), after, "cutoff {cutoff}");
                assert_eq!(
                    model.get_cut_position().to_bits(),
                    handle.to_bits(),
                    "cutoff {cutoff}"
                );
            }
            assert!(moved.take().is_empty() && changed.take().is_empty());

            move_and_replan(&ui, 4);
            move_and_replan(&ui, 4);
            assert_eq!(moved.take().len(), 1, "the second call moved nothing");
            assert_eq!(changed.take(), [] as [(); 0]);
        });
    }

    #[test]
    fn the_concave_geometry_carries_the_tools_of_the_cut_steps() {
        let design = Design::concave_fixture();
        let solved = design.solve().expect("the fixture solves");
        let count = design.preview_step_count();
        assert!(
            cut_geometry(&design, Some(&solved), Some(3))
                .tools
                .is_empty(),
            "the groove is step 4"
        );
        let grooved = cut_geometry(&design, Some(&solved), Some(4));
        assert_eq!(grooved.tools.len(), 8);
        assert_eq!(grooved.placements.len(), 8);
        let finished = cut_geometry(&design, Some(&solved), None);
        assert_eq!(finished.tools.len(), 12);
        assert_eq!(
            cut_geometry(&design, Some(&solved), Some(count))
                .tools
                .len(),
            12
        );
    }
}
