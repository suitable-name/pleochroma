//! Tests of the Tune view's plain parts: the tier list and its order, "Next Tier", the
//! Baseline's angles, the mini sweep's reading (best, plateau, Jump to Best, basis, cache), the
//! chart; the texts are in `texts`.

mod ids;
mod refusals;
mod sweep_choices;
mod texts;

use super::{
    mini_sweep::{self, Basis, Cache, FIGURES, InputsCache, basis_is_current},
    order::{
        Side, TierInfo, apply_custom_order, baseline_angles, move_tier, next_untuned, side_of,
        step_target, tier_infos, tunable_at, tuning_order,
    },
    present::{
        ChartMarks, ListInput, Visibility, change_text, chart_marks, figure_names, format_angle,
        listed_tier, readout, tier_row_views, title_text,
    },
};
use crate::{
    EditorSession,
    session::InlineAngle,
    sweep::{RowMetrics, SweepOutcome, SweepRow, format_angle_input, nudged_angle},
};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta, TierId};
use std::collections::BTreeSet;

#[test]
fn a_tier_is_accepted_only_with_its_trial() {
    use super::order::accept;

    let mut accepted = BTreeSet::from([TierId(2)]);
    assert_eq!(
        accept(&mut accepted, TierId(6), None),
        Err("The tier was not accepted: its trial could not be recorded. Try again.")
    );
    assert_eq!(accepted, BTreeSet::from([TierId(2)]));
    assert_eq!(accept(&mut accepted, TierId(6), Some(3)), Ok(()));
    assert_eq!(accepted, BTreeSet::from([TierId(2), TierId(6)]));
    assert_eq!(accept(&mut accepted, TierId(6), Some(4)), Ok(()));
    assert_eq!(accepted, BTreeSet::from([TierId(2), TierId(6)]));
}

fn round_brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.ensure_tier_ids();
    design
}

/// The Rich Teaching Design (session template 5), the stone the Tune lesson starts from.
fn rich_design() -> Design {
    crate::templates::gallery_design(5).expect("the Rich Teaching Design template builds")
}

fn info(index: usize, code: &str, name: &str, angle_deg: f64, side: Side) -> TierInfo {
    TierInfo {
        index,
        id: None,
        code: code.to_owned(),
        name: name.to_owned(),
        angle_deg,
        side,
        driven: false,
        relation: None,
    }
}

/// A design's tiers as the list sees them: a pavilion main that is not first, a crown main, two
/// other crown tiers (numbered out of order), a pavilion tier and a girdle tier.
fn sample_infos() -> Vec<TierInfo> {
    vec![
        info(0, "C3", "Upper Girdle", 41.0, Side::Crown),
        info(1, "G1", "Girdle", 90.0, Side::Girdle),
        info(2, "P2", "Lower Girdle", -42.5, Side::Pavilion),
        info(3, "C2", "Star", 15.0, Side::Crown),
        info(4, "C1", "Crown Main", 34.5, Side::Crown),
        info(5, "P1", "Pavilion Main", -41.0, Side::Pavilion),
    ]
}

#[test]
fn a_table_and_a_culet_have_no_side_and_a_girdle_tier_has_no_angle_to_tune() {
    assert_eq!(side_of(0.0), None);
    assert_eq!(side_of(-0.0), None);
    assert_eq!(side_of(34.5), Some(Side::Crown));
    assert_eq!(side_of(-41.0), Some(Side::Pavilion));
    assert_eq!(side_of(90.0), Some(Side::Girdle));
    assert!(!info(1, "G1", "Girdle", 90.0, Side::Girdle).tunable());
    let mut driven = info(2, "P2", "Lower Girdle", -42.5, Side::Pavilion);
    assert!(driven.tunable());
    driven.driven = true;
    assert!(!driven.tunable());
}

#[test]
fn the_list_leaves_out_a_table_and_a_culet() {
    let design = round_brilliant();
    let infos = tier_infos(&design);
    let listed: Vec<usize> = infos.iter().map(|info| info.index).collect();
    // Table (0) and Culet (7) are not listed; the Girdle (4) is.
    assert_eq!(listed, vec![1, 2, 3, 4, 5, 6]);
    assert!(infos.iter().all(|info| !info.code.is_empty()));
}

#[test]
fn the_tuning_order_starts_with_the_mains_and_ends_with_the_girdle() {
    let order = tuning_order(&sample_infos());
    // Pavilion main, crown main, the other crown tiers by code, the other pavilion tiers, the
    // girdle.
    assert_eq!(order, vec![5, 4, 3, 0, 2, 1]);
    let design = round_brilliant();
    let order = tuning_order(&tier_infos(&design));
    assert_eq!(order.len(), 6);
    assert_eq!(&order[..2], &[5, 2], "Pavilion Main, then Crown Main");
    assert_eq!(*order.last().expect("a girdle"), 4);
    let mut middle = order[2..5].to_vec();
    middle.sort_unstable();
    assert_eq!(middle, vec![1, 3, 6]);
    assert_eq!(order[4], 6, "the pavilion tier follows the crown tiers");
}

#[test]
fn a_main_is_found_by_its_code_when_no_name_says_main() {
    let infos = vec![
        info(0, "C2", "Break", 40.0, Side::Crown),
        info(1, "C1", "First", 35.0, Side::Crown),
        info(2, "P1", "Deep", -42.0, Side::Pavilion),
    ];
    assert_eq!(tuning_order(&infos), vec![2, 1, 0]);
}

#[test]
fn the_cutters_order_comes_first_and_survives_a_changed_design() {
    let order = vec![5, 4, 3, 0, 2, 1];
    assert_eq!(apply_custom_order(&order, &[]), order);
    assert_eq!(apply_custom_order(&order, &[3, 5]), vec![3, 5, 4, 0, 2, 1]);
    // A tier the design lost is skipped; one named twice counts once.
    assert_eq!(
        apply_custom_order(&order, &[9, 3, 3]),
        vec![3, 5, 4, 0, 2, 1]
    );
}

#[test]
fn a_tier_moves_one_place_and_stops_at_the_ends() {
    let mut order = vec![5, 4, 3];
    assert!(move_tier(&mut order, 4, true));
    assert_eq!(order, vec![4, 5, 3]);
    assert!(!move_tier(&mut order, 4, true), "already first");
    assert!(move_tier(&mut order, 4, false));
    assert_eq!(order, vec![5, 4, 3]);
    assert!(!move_tier(&mut order, 3, false), "already last");
    assert!(!move_tier(&mut order, 8, true), "not in the list");
}

#[test]
fn next_tier_skips_accepted_and_untunable_tiers_and_wraps_around() {
    let order = vec![5, 4, 3, 0, 2, 1];
    let tunable = |tier: usize| tier != 1;
    let mut accepted = BTreeSet::new();
    assert_eq!(next_untuned(&order, Some(5), &tunable, &accepted), Some(4));
    accepted.insert(4);
    assert_eq!(next_untuned(&order, Some(5), &tunable, &accepted), Some(3));
    // After the last tunable tier it wraps to the first one that is left.
    assert_eq!(next_untuned(&order, Some(2), &tunable, &accepted), Some(5));
    // Nothing is picked when every other tunable tier is accepted.
    accepted.extend([3, 0, 2]);
    assert_eq!(next_untuned(&order, Some(5), &tunable, &accepted), None);
    // With no tier picked the first one that is left is.
    assert_eq!(next_untuned(&order, None, &tunable, &accepted), Some(5));
    assert_eq!(next_untuned(&[], None, &tunable, &accepted), None);
}

#[test]
fn the_baselines_angle_of_a_tier_is_found_by_place_then_by_name() {
    let baseline = round_brilliant();
    let mut design = baseline.clone();
    design.tiers[5].angle_deg = -41.5;
    let angles = baseline_angles(&baseline, &design);
    assert_eq!(angles.len(), design.tiers.len());
    assert_eq!(angles[5], Some(-41.0), "the Baseline's, not the angle now");
    // A tier added in front shifts the places; the names still find the Baseline's tiers.
    let mut shifted = baseline.clone();
    let mut extra = shifted.tiers[2].clone();
    extra.name = "Extra".to_owned();
    shifted.tiers.insert(0, extra);
    let angles = baseline_angles(&baseline, &shifted);
    assert_eq!(angles[0], None, "the Baseline has no such tier");
    assert_eq!(angles[3], Some(34.5), "Crown Main");
}

/// Revert goes by the tier's ID. Two unnamed tiers that swapped places each get their own
/// Baseline angle back; matching by place would hand each the other's.
#[test]
fn the_baselines_angle_follows_the_tier_id_through_a_reorder_of_unnamed_tiers() {
    let mut baseline = round_brilliant();
    baseline.ensure_tier_ids();
    for tier in &mut baseline.tiers {
        tier.name.clear();
    }
    let mut design = baseline.clone();
    let (a, b) = (4, 5);
    assert_ne!(baseline.tiers[a].angle_deg, baseline.tiers[b].angle_deg);
    design.tiers.swap(a, b);
    design.tier_ids.swap(a, b);
    let angles = baseline_angles(&baseline, &design);
    assert_eq!(
        angles[a],
        Some(baseline.tiers[b].angle_deg),
        "the tier now at a was b"
    );
    assert_eq!(angles[b], Some(baseline.tiers[a].angle_deg));
}

/// Acceptance is kept by tier ID. A reorder moves the tick with the tier, and a removed
/// tier's tick is gone; storing the index would tick the tier that took the accepted one's
/// place.
#[test]
fn an_accepted_tick_follows_the_tier_id_through_a_reorder_and_a_removal() {
    use super::order::accepted_positions;
    let mut design = round_brilliant();
    let (a, b) = (4, 5);
    let accepted: BTreeSet<_> = [design.tier_id_at(a).expect("an id")].into();
    assert_eq!(accepted_positions(&accepted, &design), BTreeSet::from([a]));
    design.tiers.swap(a, b);
    design.tier_ids.swap(a, b);
    assert_eq!(accepted_positions(&accepted, &design), BTreeSet::from([b]));
    design.tiers.remove(b);
    design.tier_ids.remove(b);
    assert!(accepted_positions(&accepted, &design).is_empty());
}

#[test]
fn rows_carry_the_change_the_accepted_mark_and_the_note_of_a_driven_tier() {
    let mut infos = sample_infos();
    infos[2].driven = true;
    infos[2].relation = Some("P1 - 2".to_owned());
    let order = tuning_order(&infos);
    let baseline = vec![None, None, None, None, Some(34.0), Some(-40.75)];
    let accepted: BTreeSet<usize> = BTreeSet::from([4]);
    let rows = tier_row_views(&ListInput {
        infos: &infos,
        order: &order,
        baseline: &baseline,
        accepted: &accepted,
        selected: Some(5),
    });
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[0].tier, 5);
    assert_eq!(rows[0].change, "40.75 \u{2192} 41.00");
    assert!(rows[0].selected && rows[0].selectable && !rows[0].moves.up && rows[0].moves.down);
    assert!(rows[1].accepted, "Crown Main was accepted");
    assert_eq!(rows[1].change, "34.00 \u{2192} 34.50");
    let driven = rows
        .iter()
        .find(|row| row.tier == 2)
        .expect("the driven tier");
    assert!(!driven.selectable);
    assert_eq!(driven.note, "follows P1 - 2");
    assert_eq!(driven.change, "");
    let girdle = rows
        .iter()
        .find(|row| row.tier == 1)
        .expect("the girdle tier");
    assert!(!girdle.selectable && !girdle.note.is_empty() && !girdle.moves.down);
}

#[test]
fn the_first_and_the_last_row_have_one_way_to_move() {
    let infos = sample_infos();
    let moves = |order: &[usize]| -> Vec<(bool, bool)> {
        tier_row_views(&ListInput {
            infos: &infos,
            order,
            baseline: &[],
            accepted: &BTreeSet::new(),
            selected: None,
        })
        .iter()
        .map(|row| (row.moves.up, row.moves.down))
        .collect()
    };
    assert_eq!(moves(&[5, 4, 3]), [(false, true), (true, true), (true, false)]);
    assert_eq!(moves(&[5]), [(false, false)]);
    assert_eq!(moves(&[]), [] as [(bool, bool); 0]);
}

#[test]
fn angles_and_titles_read_like_the_tier_table() {
    assert_eq!(format_angle(-41.25), "41.25\u{b0}");
    assert_eq!(change_text(Some(-40.75), -41.25), "40.75 \u{2192} 41.25");
    assert_eq!(
        change_text(Some(-41.0), -41.001),
        "",
        "under half a hundredth is no change"
    );
    assert_eq!(change_text(None, -41.0), "");
    let main = info(5, "P1", "Pavilion Main", -41.25, Side::Pavilion);
    assert_eq!(title_text(&main), "PAVILION MAIN (P1) 41.25\u{b0}");
    let bare = info(6, "P2", "P2", -42.0, Side::Pavilion);
    assert_eq!(title_text(&bare), "P2 42.00\u{b0}");
}

fn figures(brilliance_pct: f32, windowing_pct: f32) -> RowMetrics {
    RowMetrics {
        brilliance_pct,
        windowing_pct,
        extinction_pct: 5.0,
        fire_index: 1.0,
        scintillation_pct: 20.0,
        yield_pct: Some(30.0),
        warning_count: 0,
        has_girdle: true,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        aset: None,
        tilt: None,
    }
}

fn row(angle_deg: f64, is_current: bool, metrics: Option<RowMetrics>) -> SweepRow {
    SweepRow {
        angle_deg,
        is_current,
        metrics,
        notes: Vec::new(),
    }
}

/// A pavilion sweep: brilliance 70, 76, 77, 78, 71 over 40.0 to 42.0 degrees; the row at 41.0
/// (77) is the current one and 41.5 (78) is the best.
fn sample_rows() -> Vec<SweepRow> {
    vec![
        row(-40.0, false, Some(figures(70.0, 10.0))),
        row(-40.5, false, Some(figures(76.0, 9.0))),
        row(-41.0, true, Some(figures(77.0, 8.0))),
        row(-41.5, false, Some(figures(78.0, 7.0))),
        row(-42.0, false, Some(figures(71.0, 12.0))),
    ]
}

#[test]
fn the_chart_marks_land_on_the_line() {
    let rows = sample_rows();
    let marks = chart_marks(&rows, 0, -41.0);
    assert!(marks.commands.starts_with("M "));
    let (best_x, best_y) = marks.best.expect("a best angle");
    let (current_x, current_y) = marks.current.expect("the tier's angle");
    // The best angle is the highest point: the smallest y. Both are inside the plot.
    assert!(best_y < current_y);
    assert!(current_x > 2.0 && best_x > current_x && best_x < 98.0);
    // A tier angle outside the swept range has no mark.
    assert!(chart_marks(&rows, 0, -45.0).current.is_none());
    // One band for the three neighbouring rows, inside the plot.
    assert_eq!(marks.plateau.len(), 1);
    let (left, width) = marks.plateau[0];
    assert!(left >= 0.0 && left + width <= 100.0 && width > 0.0);
    assert_eq!(marks.axis_low, "40.00\u{b0}");
    assert_eq!(marks.axis_high, "42.00\u{b0}");
    assert_eq!(marks.range_text, "Brilliance 70.00 to 78.00 %");
    assert_eq!(chart_marks(&rows, 99, -41.0), ChartMarks::default());
}

#[test]
fn the_readout_follows_the_pointer_then_names_the_best_angle() {
    let rows = sample_rows();
    let best = readout(&rows, 0, None, Visibility::default());
    assert!(best.starts_with("Best (Brilliance): 41.50\u{b0}"), "{best}");
    let hovered = readout(&rows, 0, Some(2), Visibility::default());
    assert!(hovered.starts_with("41.00\u{b0} (current)"), "{hovered}");
    assert_eq!(readout(&[], 0, None, Visibility::default()), "");
    assert_eq!(readout(&rows, 99, None, Visibility::default()), "");
}

#[test]
fn visibility_changes_curves_and_values_without_changing_the_objectives_best_angle() {
    let rows = sample_rows();
    let before = chart_marks(&rows, 0, -41.0);
    let mut visible = Visibility::default();
    assert!(visible.toggle(0));
    assert!(visible.toggle(1));
    assert!(!visible.shown(0));
    assert!(!visible.shown(1));
    assert!(visible.shown(2));
    let text = readout(&rows, 0, None, visible);
    assert!(text.starts_with("Best (Brilliance): 41.50°"), "{text}");
    assert!(text.contains("Extinction 5.00 %"));
    assert!(!text.contains("Brilliance 78.00"));
    assert!(!text.contains("Windowing"));
    assert_eq!(chart_marks(&rows, 0, -41.0), before);
    assert_eq!(mini_sweep::jump_target(&rows, 0, -41.0), Some(-41.5));
}

#[test]
fn multi_metric_legend_keeps_real_units_flat_curves_and_invalid_gaps() {
    let mut measured = sample_rows();
    measured[2].metrics = None;
    let curves = crate::tune_view::metric_row_views(&measured, Visibility::default());
    assert_eq!(curves.len(), 5);
    assert!(curves.iter().all(|curve| curve.shown));
    assert_eq!(curves[0].range_text, "Brilliance 70.00 to 78.00 %");
    assert_eq!(curves[3].range_text, "Fire 1.00 to 1.00 %");
    assert_eq!(curves[4].range_text, "Scintillation 20.00 to 20.00 %");
    for curve in &curves {
        assert_eq!(curve.commands.matches('M').count(), 2, "{}", curve.label);
    }
    assert!(
        curves[3].commands.contains("50.00"),
        "a flat metric stays centered"
    );
    assert!(
        crate::tune_view::metric_row_views(&[], Visibility::default())
            .iter()
            .all(|curve| curve.commands.is_empty())
    );
}

#[test]
fn all_metrics_can_be_hidden_and_reenabled_and_invalid_callbacks_are_ignored() {
    let mut visible = Visibility::default();
    assert!(!visible.toggle(-1));
    assert!(!visible.toggle(i32::MAX));
    for index in 0..i32::try_from(FIGURES.len()).unwrap() {
        assert!(visible.toggle(index));
    }
    assert_eq!(visible.selected(), [] as [crate::sweep::SweepMetric; 0]);
    assert!(
        (0..FIGURES.len()).all(|index| !visible.shown(index)),
        "no figure stays shown"
    );
    assert!(visible.toggle(3));
    assert_eq!(visible.selected(), vec![crate::sweep::SweepMetric::Fire]);
}

#[test]
fn a_sweep_is_a_sweep_of_the_design_without_the_tiers_own_angle() {
    let design = round_brilliant();
    let basis = Basis::of(&design, 3, 5);
    // A nudge of the swept tier itself keeps the basis.
    let mut nudged = design.clone();
    nudged.tiers[5].angle_deg = -41.1;
    assert_eq!(Basis::of(&nudged, 3, 5), basis);
    // Another tier's angle, another design or another tier is another basis.
    let mut other = design.clone();
    other.tiers[2].angle_deg = 35.0;
    assert_ne!(Basis::of(&other, 3, 5), basis);
    assert_ne!(Basis::of(&design, 4, 5), basis);
    assert_ne!(Basis::of(&design, 3, 2), basis);
}

/// The basis covers every input of the design but the swept angle. A change of the preform,
/// the Crystal Axis or the effects makes a drawn sweep stale, so Jump to Best never applies
/// advice for another stone.
#[test]
fn a_sweep_basis_changes_with_the_preform_the_axis_and_the_effects() {
    let design = round_brilliant();
    let basis = Basis::of(&design, 3, 5);
    let mut preform = design.clone();
    preform.preform = PreformSpec::block(2.5, 1.0, 2.0);
    assert_ne!(Basis::of(&preform, 3, 5), basis);
    let mut axis = design;
    axis.render_effects.c_axis_override_enabled = !axis.render_effects.c_axis_override_enabled;
    assert_ne!(Basis::of(&axis, 3, 5), basis);
}

/// The one rule of Jump to Best and a chart click: a chart is current only for exactly the
/// basis the design has now. A changed mast, preform, Crystal Axis, effect, a reordered tier,
/// a custom material edited in place (its optics stamp) or a chart that was never drawn each
/// make it stale.
#[test]
fn a_chart_is_current_only_for_the_basis_the_design_has_now() {
    use pleochroma::geometry::meet_solver::MeetConstraint;
    let design = round_brilliant();
    let shown = Basis::of(&design, 3, 5).with_optics("rutile;optics=aa".to_owned());
    let same = Basis::of(&design, 3, 5).with_optics("rutile;optics=aa".to_owned());
    assert!(basis_is_current(Some(&shown), &same));
    assert!(!basis_is_current(None, &same), "no chart drawn");

    let stale = |changed: &Design, optics: &str| {
        let now = Basis::of(changed, 3, 5).with_optics(optics.to_owned());
        !basis_is_current(Some(&shown), &now)
    };
    let mut mast = design.clone();
    mast.tiers[2].constraint = MeetConstraint::ScaleReference(1.234);
    assert!(stale(&mast, "rutile;optics=aa"), "a mast");
    let mut preform = design.clone();
    preform.preform = PreformSpec::block(2.5, 1.0, 2.0);
    assert!(stale(&preform, "rutile;optics=aa"), "the preform");
    let mut axis = design.clone();
    axis.render_effects.c_axis_override_enabled = !axis.render_effects.c_axis_override_enabled;
    assert!(stale(&axis, "rutile;optics=aa"), "the axis");
    let mut effects = design.clone();
    effects.render_effects.c_axis_tilt_deg += 5.0;
    assert!(stale(&effects, "rutile;optics=aa"), "the effects");
    let mut reordered = design.clone();
    reordered.tiers.swap(0, 2);
    assert!(stale(&reordered, "rutile;optics=aa"), "a reordered tier");
    assert!(
        stale(&design, "rutile;optics=bb"),
        "the material edited in place"
    );
    assert!(
        !stale(&design, "rutile;optics=aa"),
        "control: nothing moved"
    );
    let mut own_angle = design;
    own_angle.tiers[5].angle_deg = -41.1;
    assert!(
        !stale(&own_angle, "rutile;optics=aa"),
        "the swept tier's own angle is free"
    );
}

/// The digest of the design's inputs is worked out when the design moved (epoch, generation or
/// tier), not at every tick: repeated looks at the same revision walk the design once.
#[test]
fn the_inputs_digest_is_worked_out_once_per_design_revision() {
    let design = round_brilliant();
    let mut cache = InputsCache::default();
    let first = cache.digest(&design, 3, 10, 5);
    for _ in 0..3 {
        assert_eq!(cache.digest(&design, 3, 10, 5), first);
    }
    assert_eq!(cache.walks(), 1);
    assert_eq!(first, mini_sweep::inputs_digest(&design, 5));
    // A new generation (an edit) and another tier walk again.
    let mut edited = design.clone();
    edited.tiers[2].angle_deg = 35.0;
    assert_ne!(cache.digest(&edited, 3, 11, 5), first);
    assert_eq!(cache.walks(), 2);
    let _ = cache.digest(&edited, 3, 11, 2);
    assert_eq!(cache.walks(), 3);
}

/// An arrow key searches until a tier can be tuned, however many rows are disabled in a row.
#[test]
fn an_arrow_key_searches_past_any_run_of_disabled_rows() {
    let order = [4, 0, 1, 2, 3];
    let tunable = |tier: usize| tier == 4 || tier == 3;
    // Down from the first row passes the three disabled ones.
    assert_eq!(step_target(&order, 0, 1, &tunable), Some(3));
    // Up from the last passes them the other way.
    assert_eq!(step_target(&order, 4, -1, &tunable), Some(4));
    // Nothing eligible beyond the ends, and a position that is not a row.
    assert_eq!(step_target(&order, 4, 1, &tunable), None);
    assert_eq!(step_target(&order, 0, -1, &tunable), None);
    assert_eq!(step_target(&order, 9, 1, &tunable), None);
    assert_eq!(step_target(&order, 1, 0, &tunable), None);
}

#[test]
fn the_mini_sweep_plans_two_degrees_each_side_in_quarter_degree_steps() {
    let design = round_brilliant();
    let plan = mini_sweep::plan(&design, 5).expect("the pavilion main can be swept");
    assert_eq!(plan.tier, 5);
    assert_eq!(plan.angles.len(), 17);
    assert!(
        (plan.angles[0] + 39.0).abs() < 1e-9,
        "the flattest is 39 degrees"
    );
    assert!((plan.angles[16] + 43.0).abs() < 1e-9);
    assert!((plan.angles[plan.current_row] + 41.0).abs() < 1e-9);
    // The girdle and the table cannot be swept.
    assert!(mini_sweep::plan(&design, 4).is_err());
    assert!(mini_sweep::plan(&design, 0).is_err());
}

#[test]
fn the_cache_keeps_a_sweep_per_basis_and_drops_the_oldest() {
    let design = round_brilliant();
    let outcome = |tier: usize| SweepOutcome {
        tier,
        tier_name: "x".to_owned(),
        current_deg: -41.0,
        requested: 5,
        cancelled: false,
        tilt_average: false,
        rows: sample_rows(),
    };
    let mut cache = Cache::default();
    let first = Basis::of(&design, 1, 5);
    cache.put(first.clone(), outcome(5));
    assert!(cache.get(&first).is_some());
    for epoch in 2..20 {
        cache.put(Basis::of(&design, epoch, 5), outcome(5));
    }
    assert!(cache.get(&first).is_none(), "the oldest is dropped");
    assert!(cache.get(&Basis::of(&design, 19, 5)).is_some());
    cache.clear();
    assert!(cache.get(&Basis::of(&design, 19, 5)).is_none());
}

#[test]
fn the_figure_list_matches_the_strips_figures()
 {
    assert_eq!(FIGURES.len(), 5);
    assert_eq!(
        figure_names(),
        [
            "Brilliance",
            "Windowing",
            "Extinction",
            "Fire",
            "Scintillation"
        ]
    );
}

fn selection_infos() -> Vec<TierInfo> {
    [
        (1, Side::Crown, false),
        (4, Side::Girdle, false),
        (5, Side::Pavilion, false),
        (7, Side::Crown, true),
    ]
    .into_iter()
    .map(|(index, side, driven)| TierInfo {
        index,
        id: None,
        code: index.to_string(),
        name: format!("Tier {index}"),
        angle_deg: if side == Side::Girdle { 90.0 } else { 40.0 },
        side,
        driven,
        relation: driven.then(|| "C1".into()),
    })
    .collect()
}

#[test]
fn a_facet_pick_highlights_its_design_tier_in_a_reordered_list() {
    let infos = selection_infos();
    let selected = listed_tier(&infos, 1);
    let rows = tier_row_views(&ListInput {
        infos: &infos,
        order: &[5, 7, 1, 4],
        baseline: &[],
        accepted: &BTreeSet::new(),
        selected,
    });
    assert!(rows[2].selected);
    assert_eq!(rows[2].tier, 1);
    assert!(!rows[0].selected);
}

#[test]
fn a_non_tunable_facet_selects_its_row_without_enabling_a_tune_request() {
    let infos = selection_infos();
    for tier in [4, 7] {
        assert_eq!(listed_tier(&infos, tier), usize::try_from(tier).ok());
        let shown = infos
            .iter()
            .find(|info| i32::try_from(info.index).ok() == Some(tier))
            .expect("a listed tier");
        assert!(
            !shown.tunable(),
            "a non-tunable tier enables no tune request"
        );
    }
    // The girdle and the culet of the brilliant are no tier a tune request can name.
    for tier in [4, 7] {
        assert!(!tunable_at(&round_brilliant(), tier));
    }
    // Deselect, omitted table/culet and out-of-range rows clear the Tune choice.
    for tier in [-1, 0, 9, i32::MAX] {
        assert_eq!(listed_tier(&infos, tier), None);
    }
}

#[test]
fn next_uses_the_next_tier_identity_rather_than_the_list_position() {
    let infos = selection_infos();
    let next = next_untuned(
        &[5, 7, 1, 4],
        Some(5),
        &|tier| {
            infos
                .iter()
                .any(|info| info.index == tier && info.tunable())
        },
        &BTreeSet::new(),
    )
    .expect("another tunable tier");
    assert_eq!(next, 1);
    assert_eq!(
        listed_tier(&infos, i32::try_from(next).expect("tier fits")),
        Some(1)
    );
}

#[test]
fn the_rich_design_tunes_the_pavilion_main_first() {
    let rich = rich_design();
    let infos = tier_infos(&rich);
    let order = tuning_order(&infos);
    let name_of = |tier: usize| {
        infos
            .iter()
            .find(|info| info.index == tier)
            .map_or("", |info| info.name.as_str())
    };
    assert_eq!(order.first().copied().map(name_of), Some("Pavilion Main"));
    assert_eq!(order.get(1).copied().map(name_of), Some("Crown Main"));
}

#[test]
fn accepting_a_tier_makes_next_skip_it() {
    let rich = rich_design();
    let infos = tier_infos(&rich);
    let order = tuning_order(&infos);
    let tunable = |tier: usize| {
        infos
            .iter()
            .any(|info| info.index == tier && info.tunable())
    };
    let position = |name: &str| {
        infos
            .iter()
            .find(|info| info.name == name)
            .expect("the tier is listed")
            .index
    };
    let pavilion = position("Pavilion Main");
    let crown = position("Crown Main");
    assert_eq!(
        next_untuned(&order, None, &tunable, &BTreeSet::new()),
        Some(pavilion)
    );
    let accepted = BTreeSet::from([pavilion]);
    assert_eq!(next_untuned(&order, None, &tunable, &accepted), Some(crown));
    assert_eq!(
        next_untuned(&order, Some(pavilion), &tunable, &accepted),
        Some(crown)
    );
}

#[test]
fn the_title_of_a_nudged_pavilion_main_reads_40_10() {
    let template = crate::templates::template_spec(5).expect("the Rich Teaching Design template");
    let spec = template.fresh_spec(template.default_material_selection());
    let mut session = EditorSession::from_template(spec, 5);
    let main = tier_infos(&session.design)
        .into_iter()
        .find(|info| info.name == "Pavilion Main")
        .expect("the rich design lists its pavilion main");
    let current = session.design.tiers[main.index].angle_deg;
    let wanted = nudged_angle(current, 0.1).expect("40.10 stays inside the sweep range");
    assert_eq!(wanted, 40.1);
    let applied = session.set_tier_angle_from_text(main.index, &format_angle_input(wanted));
    assert!(
        matches!(applied, Ok(InlineAngle::Applied(_))),
        "{applied:?}"
    );
    let nudged = tier_infos(&session.design)
        .into_iter()
        .find(|info| info.index == main.index)
        .expect("the pavilion main is still listed");
    assert_eq!(title_text(&nudged), "PAVILION MAIN (P1) 40.10\u{b0}");
}
