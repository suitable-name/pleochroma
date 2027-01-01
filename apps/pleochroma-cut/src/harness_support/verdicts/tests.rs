//! Unit tests of the tutorial video verdicts.

use super::{
    RenderWait, SettleSeen, SolveSeen, VerdictSeen, acceptance_stored, expected_axis_preset, fit_matches_input, fit_residual_bounded, framing_reached,
    hover_readout_fresh, new_generation, offset_applied, open_receipt, settle_failure,
    survivors_are_unticked, variant_index, wheel_to_fit,
};

mod history_tests;
mod picture_tests;
mod settlement_tests;

fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// An expired solve, verdict or render wait fails the step.
#[test]
fn an_expired_settle_wait_fails_the_step() {
    assert!(settle_failure(SettleSeen::default()).is_none());
    for solve in [SolveSeen::Running, SolveSeen::Canceled] {
        let solving = SettleSeen {
            solve,
            ..SettleSeen::default()
        };
        assert!(settle_failure(solving).is_some_and(|why| why.contains("solve")));
    }
    for seen in [VerdictSeen::Busy, VerdictSeen::Stale] {
        let verdict = SettleSeen {
            verdict: seen,
            ..SettleSeen::default()
        };
        assert!(settle_failure(verdict).is_some_and(|why| why.contains("verdict")));
    }
    let refused = SettleSeen {
        render: RenderWait::Refused,
        ..SettleSeen::default()
    };
    assert!(settle_failure(refused).is_some_and(|why| why.contains("refused")));
    let traced = SettleSeen {
        render: RenderWait::Pending,
        ..SettleSeen::default()
    };
    assert!(settle_failure(traced).is_some_and(|why| why.contains("traced")));
    let landed = SettleSeen {
        render: RenderWait::Landed,
        ..SettleSeen::default()
    };
    assert!(settle_failure(landed).is_none());
}

/// A result that landed and finished between two polling ticks still counts,
/// and a result that never landed does not, whatever the busy flags say.
#[test]
fn a_new_result_is_a_moved_counter_not_a_busy_flag() {
    assert!(new_generation(4, 5));
    assert!(new_generation(4, 9));
    assert!(!new_generation(4, 4));
    assert!(!new_generation(4, 3));
}

/// An overlay that mounts while the camera gesture runs changes both the Fit distance and the
/// wheel's zoom range; the wheel must be aimed at the live Fit, not the one read before the
/// pointer move.
#[test]
fn a_fit_read_before_an_overlay_mounts_is_not_the_gesture_target() {
    use pleochroma_solid::preview::camera::{
        Framing, FreeBand, orbit_distance_bounds_in, zoom_step,
    };
    let radius = 1.0204;
    let before = FreeBand::new(902.0, 890.0, 383.0, 112.0);
    let after = FreeBand::new(902.0, 890.0, 435.0, 112.0);
    let stale_fit = Framing::of(radius, before).distance * 1.08;
    let live_fit = Framing::of(radius, after).distance * 1.08;
    assert!(stale_fit > 7.0, "stale fit {stale_fit}");
    assert!(live_fit < 4.0, "live fit {live_fit}");
    let distance = 3.487;
    let landed = zoom_step(distance, wheel_to_fit(distance, stale_fit), radius, after);
    let (_, max) = orbit_distance_bounds_in(radius, after);
    assert!(landed <= max + 1e-6);
    assert!(!framing_reached(
        (0.60, 0.55, landed),
        (0.60, 0.55),
        stale_fit
    ));
    let settled = zoom_step(distance, wheel_to_fit(distance, live_fit), radius, after);
    assert!(framing_reached(
        (0.60, 0.55, settled),
        (0.60, 0.55),
        live_fit
    ));
}

/// File > Open is proven by a receipt of the requested path, not by a design
/// being present after the click.
#[test]
fn file_open_needs_a_receipt_of_the_requested_path() {
    let before = strings(&["C:\\work\\old.psdd"]);
    let mut after = before.clone();
    assert!(open_receipt("C:\\work\\tutorial-design.psdd", &before, &after).is_err());
    after.push("C:\\work\\other.psdd".to_owned());
    assert!(open_receipt("C:\\work\\tutorial-design.psdd", &before, &after).is_err());
    let mut right = before.clone();
    right.push("c:/work/Tutorial-Design.psdd".to_owned());
    assert!(open_receipt("C:\\work\\tutorial-design.psdd", &before, &right).is_ok());
    let mut twice = right.clone();
    twice.push("c:/work/Tutorial-Design.psdd".to_owned());
    assert!(open_receipt("C:\\work\\tutorial-design.psdd", &before, &twice).is_err());
}

/// A preset press is only right when its own button lights, not any preset.
#[test]
fn each_axis_preset_names_the_index_it_must_light() {
    let colors = strings(&["Best Blue Face-Up", "Violet Face-Up"]);
    assert_eq!(expected_axis_preset("Through the Table", &colors), Some(0));
    assert_eq!(expected_axis_preset("In the Table Plane", &colors), Some(1));
    assert_eq!(expected_axis_preset("Along the Width", &colors), Some(2));
    assert_eq!(expected_axis_preset("Best Blue Face-Up", &colors), Some(3));
    assert_eq!(expected_axis_preset("Violet Face-Up", &colors), Some(4));
    assert_eq!(expected_axis_preset("Unknown", &colors), None);
}

/// A hover text left from an earlier point is stale; only a text this move
/// changed, with all its parts, is the readout.
#[test]
fn a_stale_hover_text_is_not_a_readout() {
    let full = "Glass n 1.54 (Center Ray) | Exit Table Reflections 3";
    assert!(hover_readout_fresh("", full, true));
    assert!(!hover_readout_fresh(full, full, true));
    assert!(!hover_readout_fresh("", full, false));
    assert!(!hover_readout_fresh("", "No Center-Ray Hit", true));
    assert!(!hover_readout_fresh("", "Glass (Center Ray)", true));
    assert!(!hover_readout_fresh(full, "", true));
}

/// A variant missing from the From variant list fails the lesson, and a name
/// that only longer entries share is ambiguous; an exact entry wins over longer ones.
#[test]
fn a_missing_or_hidden_variant_fails_the_lesson() {
    let labels = strings(&["Rubellite (Pink)", "Verdelite", "Yellow", "Yellow Gold"]);
    assert_eq!(variant_index(&labels, "Rubellite"), Ok(0));
    assert_eq!(variant_index(&labels, "Yellow"), Ok(2));
    assert!(variant_index(&labels, "Blue").is_err());
    let hidden = strings(&["Yellow Gold", "Yellow Green"]);
    assert!(variant_index(&hidden, "Yellow").is_err());
    assert!(variant_index(&[], "Yellow").is_err());
}

/// A batch Offset is right only when each ticked angle moved by the offset and
/// the others stayed; a batch Delete only when exactly the unticked rows remain.
#[test]
fn batch_edits_are_judged_by_the_values_they_leave() {
    let before = vec![
        (true, "30".to_owned()),
        (false, "41".to_owned()),
        (true, "50.5".to_owned()),
    ];
    let good = strings(&["32", "41", "52.5"]);
    assert!(offset_applied(&before, &good, 2.0));
    let moved_anything = strings(&["31", "41", "51.5"]);
    assert!(!offset_applied(&before, &moved_anything, 2.0));
    let touched = strings(&["32", "43", "52.5"]);
    assert!(!offset_applied(&before, &touched, 2.0));
    let names = vec![
        (true, "A".to_owned()),
        (false, "B".to_owned()),
        (true, "C".to_owned()),
    ];
    assert!(survivors_are_unticked(&names, &strings(&["B"])));
    assert!(!survivors_are_unticked(&names, &strings(&["A"])));
    assert!(!survivors_are_unticked(&names, &[]));
}


/// A wizard fit passes only when its zone colors are the colors the
/// photos were made of; a wrong zone count or a shifted channel fails, the order does not matter.
#[test]
fn a_fit_must_find_the_colors_of_the_photos() {
    let violet = [0.42, 0.26, 0.55];
    let green = [0.20, 0.55, 0.30];
    assert!(fit_matches_input(&[violet], &[[0.43, 0.25, 0.55]], 0.02).is_ok());
    assert!(fit_matches_input(&[violet, green], &[green, violet], 0.02).is_ok());
    assert!(fit_matches_input(&[violet], &[violet, green], 0.02).is_err());
    assert!(fit_matches_input(&[violet], &[[0.42, 0.26, 0.40]], 0.02).is_err());
    assert!(fit_matches_input(&[], &[], 0.02).is_ok());
}

/// A fit with a large or non-finite residual is not a fit of the photos,
/// whatever colors it reports.
#[test]
fn a_fit_with_a_large_residual_is_not_a_fit_of_the_photos() {
    assert!(fit_residual_bounded(1.1, 3.0).is_ok());
    assert!(fit_residual_bounded(3.0, 3.0).is_ok());
    assert!(fit_residual_bounded(3.5, 3.0).is_err());
    assert!(fit_residual_bounded(f64::NAN, 3.0).is_err());
}

/// Accept is shown by a stored color of the fitted zone count, not by a
/// button having been pressed.
#[test]
fn accept_must_leave_a_stored_color_of_the_fitted_zones() {
    assert!(acceptance_stored(true, Some(2), 2).is_ok());
    assert!(acceptance_stored(false, Some(2), 2).is_err());
    assert!(acceptance_stored(true, None, 2).is_err());
    assert!(acceptance_stored(true, Some(1), 2).is_err());
}
