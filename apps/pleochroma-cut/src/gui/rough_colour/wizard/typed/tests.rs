//! What the state takes from the typed texts.

use super::*;
use crate::gui::rough_colour::wizard::{
    state::{DEFAULT_EDGE_BAND_PX, Job},
    test_fixtures::{cylinder_state, fitted_state},
};
use pleochroma::optics::zoning::ZoneShape;
use pleochroma_cut_core::rough_plan::colour_fit::zones::{ZoneLocks, ZoneParameter};
use pleochroma_cut_test_support::markdown::Page;
use std::sync::Arc;

/// Every field as it shows `state`.
fn texts_of(state: &State) -> TypedTexts {
    let softness = state
        .geometry
        .as_ref()
        .map_or(0.0, |geometry| geometry.boundary_softness_mm);
    let params = zone_rows::param_rows(
        &state.geometry_or_empty(),
        &state.locks,
        state.selected_zone,
    )
    .into_iter()
    .map(|row| row.value)
    .collect();
    TypedTexts {
        softness: softness.to_string(),
        params,
        panel_setback: state.inputs.panel_setback_mm.to_string(),
        panel_size: state.inputs.panel_size_mm.to_string(),
        roughness: state.inputs.roughness.to_string(),
        planned: state.inputs.planned_mm.to_string(),
        iterations: state.inputs.iterations.to_string(),
        edge_band: state.edge_band_px.to_string(),
    }
}

/// Settles the texts of `state` with `change` made to them.
fn settle(state: &mut State, change: impl FnOnce(&mut TypedTexts)) -> SettleReport {
    let mut typed = texts_of(state);
    change(&mut typed);
    state.settle_typed(&typed)
}

fn softness(state: &mut State, text: &str) -> SettleReport {
    settle(state, |typed| typed.softness = text.to_owned())
}

fn softness_of(state: &State) -> f32 {
    state
        .geometry
        .as_ref()
        .map_or(0.0, |geometry| geometry.boundary_softness_mm)
}

fn refused(sentence: &str) -> SettleReport {
    SettleReport {
        refused: Some(sentence.to_owned()),
        ..SettleReport::default()
    }
}

fn changed() -> SettleReport {
    SettleReport {
        changed: true,
        ..SettleReport::default()
    }
}

#[test]
fn a_typed_softness_is_one_zone_edit_and_undo_takes_it_back() {
    let mut state = cylinder_state();
    assert_eq!(softness(&mut state, "0,5"), changed());
    assert!((softness_of(&state) - 0.5).abs() < f32::EPSILON);
    assert_eq!(state.zone_undo.len(), 1);
    for again in ["0,5", "0.50"] {
        assert_eq!(softness(&mut state, again), SettleReport::default(), "{again}");
        assert_eq!(state.zone_undo.len(), 1, "{again}");
    }
    assert!(state.undo_zone_edit());
    assert!(softness_of(&state).abs() < f32::EPSILON);
    assert_eq!(state.zone_undo, [] as [crate::gui::rough_colour::wizard::state::ZoneSnapshot; 0]);
    assert_eq!(softness(&mut state, "0"), SettleReport::default());
    assert_eq!(state.zone_undo, [] as [crate::gui::rough_colour::wizard::state::ZoneSnapshot; 0]);

    let geometry = state.geometry.clone();
    for (text, sentence) in [
        ("-1", "The softness must not be negative."),
        ("abc", "The softness is not a number."),
        ("", "The softness is not a number."),
    ] {
        assert_eq!(softness(&mut state, text), refused(sentence), "{text}");
        assert_eq!(state.geometry, geometry, "{text}");
    }

    state.job = Some(Job {
        ticket: 1,
        cancel: Arc::default(),
        epoch: 0,
    });
    assert_eq!(softness(&mut state, "0.7"), SettleReport::default());
    assert!(softness_of(&state).abs() < f32::EPSILON);

    let mut fresh = State::new();
    assert_eq!(softness(&mut fresh, "0"), SettleReport::default());
    assert!(fresh.geometry.is_none() && fresh.zone_undo.is_empty());
    assert_eq!(softness(&mut fresh, "0.5"), changed());
    let zones = fresh.geometry.as_ref().map(|g| g.zones.len());
    assert_eq!(zones, Some(0));
    assert!((softness_of(&fresh) - 0.5).abs() < f32::EPSILON);
    assert_eq!(fresh.zone_undo.len(), 1);
}

#[test]
fn a_field_is_only_written_when_it_says_something_else() {
    for (shown, value, expected) in [
        ("", 0.3, Some("0.3")),
        ("0", 0.3, Some("0.3")),
        ("0,50", 0.5, None),
        ("0.5", 0.5, None),
        ("abc", 0.3, None),
        ("0.3", 0.0, Some("0")),
        ("-1", 0.5, Some("0.5")),
    ] {
        assert_eq!(
            text_for(shown, value).as_deref(),
            expected,
            "{shown:?} {value}"
        );
    }
}

/// The inner and the outer radius of zone 1.
fn radii(state: &State) -> (f64, f64) {
    match state.geometry.as_ref().map(|g| &g.zones[0].shape) {
        Some(ZoneShape::CoaxialCylinder { r_in, r_out, .. }) => (*r_in, *r_out),
        _ => panic!("a cylinder"),
    }
}

fn params(state: &mut State, texts: &[&str]) -> SettleReport {
    settle(state, |typed| {
        typed.params = texts.iter().map(ToString::to_string).collect();
    })
}

/// The names the two rows of the cylinder show.
fn row_names() -> [String; 2] {
    let state = cylinder_state();
    let rows = zone_rows::param_rows(&state.geometry_or_empty(), &ZoneLocks::new(), 1);
    [rows[0].name.clone(), rows[1].name.clone()]
}

#[test]
fn typed_zone_numbers_are_taken_together_when_only_the_pair_is_valid() {
    let [inner, outer] = row_names();

    let mut state = cylinder_state();
    assert_eq!(params(&mut state, &["5", "8"]), changed());
    assert_eq!((radii(&state), state.zone_undo.len()), ((5.0, 8.0), 2));

    let mut state = cylinder_state();
    let report = params(&mut state, &["5", "4"]);
    let sentence = report.refused.expect("the inner radius is refused");
    assert!(sentence.starts_with(&inner), "{sentence}");
    assert!(sentence.contains("The zone edit was refused: "), "{sentence}");
    assert!(report.changed);
    assert_eq!((radii(&state), state.zone_undo.len()), ((0.0, 4.0), 1));

    let mut state = cylinder_state();
    assert_eq!(params(&mut state, &["0", "3"]), SettleReport::default());
    assert_eq!((radii(&state), state.zone_undo.len()), ((0.0, 3.0), 0));

    let mut state = cylinder_state();
    let report = params(&mut state, &["abc", "6"]);
    assert_eq!(
        report.refused,
        Some(format!("{inner}: \"abc\" is not a number."))
    );
    assert!(report.changed);
    assert_eq!((radii(&state), state.zone_undo.len()), ((0.0, 6.0), 1));

    let mut state = cylinder_state();
    assert_eq!(
        params(&mut state, &["inf", "3"]),
        refused(&format!("{inner}: The value must be a finite number."))
    );
    assert_eq!((radii(&state), state.zone_undo.len()), ((0.0, 3.0), 0));

    let mut state = cylinder_state();
    state.selected_zone = 0;
    assert_eq!(params(&mut state, &[]), SettleReport::default());

    let mut state = cylinder_state();
    let lock = ZoneEdit::Lock {
        zone: 1,
        parameter: ZoneParameter::ROut,
    };
    assert!(matches!(state.apply_lock_change(&lock), Ok(true)));
    let undo = state.zone_undo.len();
    let report = params(&mut state, &["0", "6"]);
    let sentence = report.refused.expect("the locked radius is refused");
    assert!(
        sentence.starts_with(&outer) && sentence.contains("is locked"),
        "{sentence}"
    );
    assert!(!report.changed);
    assert_eq!((radii(&state), state.zone_undo.len()), ((0.0, 3.0), undo));

    let mut state = cylinder_state();
    assert_eq!(params(&mut state, &["2,5", "3"]), changed());
    assert_eq!((radii(&state), state.zone_undo.len()), ((2.5, 3.0), 1));

    let mut state = cylinder_state();
    assert_eq!(params(&mut state, &["0", "3.0"]), SettleReport::default());
    assert_eq!((radii(&state), state.zone_undo.len()), ((0.0, 3.0), 0));

    let mut state = cylinder_state();
    let edit = ZoneEdit::SetParameter {
        zone: 1,
        parameter: ZoneParameter::ROut,
        value: 3.000_49,
    };
    assert!(matches!(state.apply_zone_edit(&edit), Ok(true)));
    assert_eq!(params(&mut state, &["0", "3"]), SettleReport::default());
    assert_eq!(radii(&state).1.to_bits(), 3.000_49_f64.to_bits());

    let mut state = cylinder_state();
    assert_eq!(params(&mut state, &["0"]), SettleReport::default());
}

#[test]
fn an_angle_nobody_touched_keeps_its_exact_value() {
    let mut state = State::new();
    let sector = ZoneShape::Sector {
        axis_point: glam::DVec3::ZERO,
        axis_dir: glam::DVec3::Z,
        angle_from: 0.1,
        angle_to: 1.234_567_8,
    };
    let add = ZoneEdit::Add {
        zone: zone_rows::placeholder_zone(sector),
        position: None,
    };
    assert!(matches!(state.apply_zone_edit(&add), Ok(true)));
    state.selected_zone = 1;
    let report = settle(&mut state, |typed| typed.params[0] = "10".to_owned());
    assert_eq!(report, changed());
    match state.geometry.as_ref().map(|g| &g.zones[0].shape) {
        Some(ZoneShape::Sector {
            angle_from,
            angle_to,
            ..
        }) => {
            assert_eq!(angle_from.to_bits(), 10f64.to_radians().to_bits());
            assert_eq!(angle_to.to_bits(), 1.234_567_8_f64.to_bits());
        }
        other => panic!("a sector, not {other:?}"),
    }
}

/// A shown fit over a frosted skin.
fn frosted_fit() -> State {
    let mut state = fitted_state();
    state.surface = SurfaceChoice::Frosted(DEFAULT_ROUGHNESS);
    state
}

#[test]
fn a_typed_roughness_reaches_every_job_and_drops_the_fit() {
    const RANGE: &str = "The roughness must be between 0.001 and 1.";
    for (text, roughness, kept, sentence) in [
        ("0.45", 0.45_f32, false, None),
        ("0,20", 0.2, true, None),
        ("0.001", 0.001, false, None),
        ("1", 1.0, false, None),
        ("0", 0.2, true, Some(RANGE)),
        ("0.0009", 0.2, true, Some(RANGE)),
        ("1.001", 0.2, true, Some(RANGE)),
        ("2", 0.2, true, Some(RANGE)),
        ("abc", 0.2, true, Some("The roughness is not a number.")),
    ] {
        let mut state = frosted_fit();
        let report = settle(&mut state, |typed| typed.roughness = text.to_owned());
        assert_eq!(report.refused.as_deref(), sentence, "{text}");
        assert_eq!(state.surface, SurfaceChoice::Frosted(roughness), "{text}");
        assert!((state.inputs.roughness - roughness).abs() < f32::EPSILON, "{text}");
        assert_eq!(state.fit.is_some(), kept, "{text}");
    }
    for surface in [SurfaceChoice::Polished, SurfaceChoice::FrostedAuto] {
        let mut state = fitted_state();
        state.surface = surface;
        let report = settle(&mut state, |typed| typed.roughness = "abc".to_owned());
        assert_eq!(report, SettleReport::default(), "{surface:?}");
        assert_eq!(state.surface, surface);
    }
}

/// Picks one of the typed texts.
type Field = fn(&mut TypedTexts) -> &mut String;

#[test]
fn a_changed_panel_drops_the_fit_and_each_number_has_its_own_sentence() {
    let mut state = fitted_state();
    let report = settle(&mut state, |typed| typed.panel_setback = "0".to_owned());
    assert_eq!(report, changed());
    assert!(state.inputs.panel_setback_mm.abs() < f64::EPSILON && state.fit.is_none());

    let mut state = fitted_state();
    let report = settle(&mut state, |typed| typed.panel_size = "150".to_owned());
    assert_eq!(report, changed());
    assert!((state.inputs.panel_size_mm - 150.0).abs() < f64::EPSILON && state.fit.is_none());

    let mut state = fitted_state();
    let report = settle(&mut state, |typed| typed.planned = "6.5".to_owned());
    assert_eq!(report, changed());
    assert!((state.inputs.planned_mm - 6.5).abs() < f64::EPSILON && state.fit.is_some());

    let setback: Field = |typed| &mut typed.panel_setback;
    let size: Field = |typed| &mut typed.panel_size;
    let planned: Field = |typed| &mut typed.planned;
    for (field, text, sentence) in [
        (setback, "-5", "The panel distance must not be negative."),
        (setback, "x", "The panel distance is not a number."),
        (size, "0", "The panel size must be positive."),
        (size, "-1", "The panel size must be positive."),
        (planned, "0", "The planned girdle width must be positive."),
        (planned, "x", "The planned girdle width is not a number."),
    ] {
        let mut state = fitted_state();
        let report = settle(&mut state, |typed| *field(typed) = text.to_owned());
        assert_eq!(report, refused(sentence), "{text}");
        assert_eq!(state.inputs, TypedInputs::default(), "{text}");
        assert!(state.fit.is_some(), "{text}");
    }

    let mut state = fitted_state();
    let report = settle(&mut state, |typed| {
        typed.panel_setback = "-5".to_owned();
        typed.planned = "0".to_owned();
        typed.panel_size = "150".to_owned();
    });
    assert_eq!(
        report.refused.as_deref(),
        Some("The panel distance must not be negative.")
    );
    assert!((state.inputs.panel_size_mm - 150.0).abs() < f64::EPSILON);

    let mut state = fitted_state();
    let shown = TypedTexts {
        panel_setback: "40".to_owned(),
        panel_size: "200".to_owned(),
        roughness: "0.2".to_owned(),
        planned: "12".to_owned(),
        ..texts_of(&state)
    };
    assert_eq!(state.settle_typed(&shown), SettleReport::default());
}

#[test]
fn the_defaults_of_the_window_are_the_constants() {
    let inputs = TypedInputs::default();
    assert_eq!(
        inputs,
        TypedInputs {
            panel_setback_mm: DEFAULT_PANEL_SETBACK_MM,
            panel_size_mm: DEFAULT_PANEL_SIZE_MM,
            roughness: DEFAULT_ROUGHNESS,
            planned_mm: DEFAULT_PLANNED_MM,
            iterations: DEFAULT_REFINE_ITERATIONS,
        }
    );
    assert_eq!(
        (
            inputs.panel_setback_mm,
            inputs.panel_size_mm,
            inputs.roughness,
            inputs.planned_mm,
            inputs.iterations,
        ),
        (40.0, 200.0, 0.2, 12.0, 3)
    );
}

#[test]
fn a_number_outside_its_range_is_refused_with_the_range() {
    let iterations_refusal = format!(
        "The refinement iterations must be a whole number from 1 to {MAX_REFINE_ITERATIONS}."
    );
    for (text, taken) in [("1", 1), ("7", 7), ("25", 25)] {
        let mut state = State::new();
        let report = settle(&mut state, |typed| typed.iterations = text.to_owned());
        assert_eq!(report, changed(), "{text}");
        assert_eq!(state.inputs.iterations, taken, "{text}");
    }
    for text in ["0", "26", "500", "2.5", "-1", "abc", ""] {
        let mut state = State::new();
        let report = settle(&mut state, |typed| typed.iterations = text.to_owned());
        assert_eq!(report, refused(&iterations_refusal), "{text}");
        assert_eq!(state.inputs.iterations, DEFAULT_REFINE_ITERATIONS, "{text}");
    }

    let band_refusal =
        format!("The edge band must be a whole number of pixels from 0 to {MAX_EDGE_BAND_PX}.");
    for (text, band, sentence) in [
        ("3", None, None),
        ("0", Some(0), None),
        ("8", Some(8), None),
        ("20", Some(20), None),
        ("21", None, Some(&band_refusal)),
        ("50", None, Some(&band_refusal)),
        ("x", None, Some(&band_refusal)),
    ] {
        let mut state = State::new();
        let report = settle(&mut state, |typed| typed.edge_band = text.to_owned());
        assert_eq!(report.edge_band, band, "{text}");
        assert_eq!(report.refused.as_ref(), sentence, "{text}");
        assert_eq!(state.edge_band_px, DEFAULT_EDGE_BAND_PX, "{text}");
    }

    let mut state = State::new();
    let report = settle(&mut state, |typed| {
        typed.iterations = "500".to_owned();
        typed.edge_band = "8".to_owned();
    });
    assert_eq!(report.edge_band, Some(8));
    assert_eq!(report.refused, Some(iterations_refusal));
}

#[test]
fn the_hints_name_the_ranges() {
    let iterations = iterations_hint();
    assert!(
        iterations.starts_with("How many rounds the zone boundaries are moved at most."),
        "{iterations}"
    );
    assert!(
        iterations.ends_with(&format!("From 1 to {MAX_REFINE_ITERATIONS}.")),
        "{iterations}"
    );
    let band = edge_band_hint();
    assert!(
        band.starts_with("How many working pixels at the stone's rim are left out"),
        "{band}"
    );
    assert!(
        band.ends_with(&format!("From 0 to {MAX_EDGE_BAND_PX}.")),
        "{band}"
    );
}

#[test]
fn the_masks_step_of_the_document_names_the_range() {
    let section = Page::open("docs/alpha/rough-color-from-photos.md").section("Step 4: Masks");
    let wanted = format!("from 0 to {MAX_EDGE_BAND_PX} (the default is {DEFAULT_EDGE_BAND_PX})");
    assert!(section.contains(&wanted), "{wanted}");
}
