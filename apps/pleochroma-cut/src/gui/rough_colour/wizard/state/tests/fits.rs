//! The fit on show: it comes and goes as one value, with how it was made and whether it is
//! stored.

use super::*;
use crate::gui::rough_colour::wizard::compare::fixtures::sample_fit;
use pleochroma_cut_core::rough_plan::colour_fit::{
    solve::{FitSetupRecord, FitSurface},
    zones::ZoneParameter,
};

/// Sets the outer radius of zone 1.
fn radius(value: f64) -> ZoneEdit {
    ZoneEdit::SetParameter {
        zone: 1,
        parameter: ZoneParameter::ROut,
        value,
    }
}

/// A shown fit over one cylinder, zone 1 selected.
fn fit_over_a_cylinder() -> State {
    let mut state = fitted_state();
    state.geometry = cylinder_state().geometry;
    state.selected_zone = 1;
    state
}

#[test]
fn the_first_move_of_a_drag_reports_the_dropped_fit() {
    let mut state = fit_over_a_cylinder();
    state.begin_zone_drag();
    assert_eq!(state.drag_zone(&radius(3.5)), Ok(true));
    assert_eq!(state.drag_zone(&radius(4.0)), Ok(false));
    assert!(!state.forget_fit());
    assert!(fitted_state().forget_fit());
}

#[test]
fn a_zone_edit_on_a_locked_number_changes_nothing() {
    let mut state = fit_over_a_cylinder();
    let lock = ZoneEdit::Lock {
        zone: 1,
        parameter: ZoneParameter::ROut,
    };
    assert!(matches!(state.apply_lock_change(&lock), Ok(true)));
    state.fit = fitted_state().fit;
    let result = state.apply_zone_edit(&radius(9.0));
    assert!(matches!(result, Err(ZoneEditError::Locked { .. })));
    assert!((outer_radius(&state) - 3.0).abs() < 1e-12);
    assert_eq!(state.zone_undo.len(), 1);
    assert!(state.fit.is_some());
}

fn setup_named(name: &str) -> FitSetupRecord {
    FitSetupRecord {
        rough_name: name.to_owned(),
        rig_name: "Rig".to_owned(),
        view_names: vec!["A".to_owned()],
        mask_notes: Vec::new(),
        surface: FitSurface::Polished,
        panel_setback_mm: 12.5,
        panel_size_mm: 60.0,
        edge_band_px: 4,
        coverage_notes: Vec::new(),
    }
}

fn restore_with(state: &mut State, setup: Option<FitSetupRecord>) {
    let mut fit = sample_fit();
    fit.setup = setup;
    state.adopt_restored(RestoredColour {
        zoned: one_zone(),
        fit: Some(fit),
        views: Vec::new(),
        problems: Vec::new(),
        revision: ColourRevision::default(),
    });
}

#[test]
fn a_restored_fit_never_carries_the_settings_of_the_fit_before_it() {
    let before = || {
        let mut fit = sample_fit();
        fit.setup = Some(setup_named("Tourmaline 1"));
        let mut state = State::new();
        state.show_fit(ShownFit {
            output: Arc::new(FitOutput::from_stored(one_zone(), fit)),
            accepted: false,
        });
        state.forget_computed();
        state.forget_zones();
        state
    };
    for setup in [Some(setup_named("Beryl 2")), None] {
        let mut state = before();
        state.compare_centre = [0.1, 0.9];
        restore_with(&mut state, setup.clone());
        let output = state.fit_output().expect("the restored fit");
        assert_eq!(output.fit.setup, setup);
        assert!(state.fit_accepted());
        assert_eq!(state.step, Step::Compare);
        assert_eq!(state.compare_centre, [0.5, 0.5]);
    }
    let mut zoned = before();
    zoned.geometry = Some(one_zone());
    restore_with(&mut zoned, Some(setup_named("Beryl 2")));
    assert!(zoned.fit_output().is_none());
}

/// A way to drop a fit and its name.
struct FitDrop {
    name: &'static str,
    apply: fn(&mut State),
}

#[test]
fn every_way_to_drop_a_fit_drops_its_acceptance() {
    let accepted = || {
        let mut state = fitted_state();
        state.mark_accepted();
        state.context = Some(context(1, Some(7)));
        state.push_zone_undo();
        state
    };
    let drops = [
        FitDrop {
            name: "forget_fit",
            apply: |state| {
                state.forget_fit();
            },
        },
        FitDrop {
            name: "forget_computed",
            apply: State::forget_computed,
        },
        FitDrop {
            name: "forget_for_reload",
            apply: State::forget_for_reload,
        },
        FitDrop {
            name: "undo",
            apply: |state| assert!(state.undo_zone_edit()),
        },
        FitDrop {
            name: "another plan",
            apply: |state| {
                assert_eq!(
                    state.adopt_plan_id(&context(1, Some(8))),
                    PlanSync::Replaced
                );
            },
        },
    ];
    for FitDrop {
        name,
        apply: drop_the_fit,
    } in drops
    {
        let mut state = accepted();
        assert!(state.fit_accepted(), "{name}");
        drop_the_fit(&mut state);
        assert!(!state.fit_accepted(), "{name}");
        assert!(state.fit_output().is_none(), "{name}");
        assert_eq!(state.facts().fit, FitState::NotDone, "{name}");
    }
    let mut empty = State::new();
    empty.mark_accepted();
    assert!(!empty.fit_accepted());
}

#[test]
fn a_new_fit_replaces_all_of_the_old_one() {
    let mut state = fitted_state();
    state.mark_accepted();
    state.compare_centre = [0.1, 0.9];
    state.step = Step::Compare;
    assert!(state.compare_request().is_some());
    assert!(state.compare_request().is_none());

    let new = Arc::new(FitOutput::clone(state.fit_output().expect("a fit")));
    state.show_fit(ShownFit {
        output: Arc::clone(&new),
        accepted: false,
    });
    assert!(Arc::ptr_eq(state.fit_output().expect("the new fit"), &new));
    assert!(!state.fit_accepted());
    assert_eq!(state.compare_centre, [0.5, 0.5]);
    assert!(state.compare_request().is_some(), "asked anew");
}
