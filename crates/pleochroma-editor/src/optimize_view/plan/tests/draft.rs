//! The two halves of a run: reading the form needs no solve, preparing it may need one.

use super::*;

#[test]
fn the_form_is_read_without_solving_the_design() {
    let vary = RunForm {
        toggles: default_toggles().with(Toggle::VaryAnchored, true),
        ..form()
    };
    read_run_form(&unsolvable(), &vary, None).expect("reading the form needs no solve");
    let error = build_run_plan(&unsolvable(), &vary).expect_err("the hinges need a solve");
    assert!(error.starts_with("Cannot measure hinges. "), "{error}");

    let design = round_brilliant();
    let solved = design.solve().expect("the design solves");
    let selection = BTreeSet::from([PAVILION_MAIN]);
    for only in [None, Some(&selection)] {
        let halves = read_run_form(&design, &vary, only)
            .expect("the form reads")
            .prepare(&design, Some(&solved));
        assert_eq!(halves, build_run_plan_for(&design, &vary, only), "{only:?}");
        if only.is_some() {
            let run = halves.expect("prepares");
            assert_eq!(run.movable_tiers, 1);
            assert_eq!(run.options.only_tiers, Some(selection.clone()));
        }
    }
}

#[test]
fn a_draft_without_a_solve_is_prepared_only_when_no_hinge_is_needed() {
    let design = adopted();
    let off = read_run_form(&design, &form(), None)
        .expect("reads")
        .prepare(&design, None)
        .expect("no hinge needed");
    assert_eq!(off.movable_tiers, 1);
    assert_eq!(
        off.options.angle_bounds,
        BTreeMap::from([(1, (-46.0, -36.0))])
    );
    assert!(off.options.anchor_hinges.is_empty());

    let vary = RunForm {
        toggles: default_toggles().with(Toggle::VaryAnchored, true),
        ..form()
    };
    let on = read_run_form(&design, &vary, None)
        .expect("reads")
        .prepare(&design, None);
    assert_eq!(
        on,
        Err("Solve every tier before measuring the hinges.".to_string())
    );
}

#[test]
fn a_field_that_cannot_be_read_stops_the_form() {
    let design = unsolvable();
    let vary = RunForm {
        toggles: default_toggles().with(Toggle::VaryAnchored, true),
        ..form()
    };
    let missing = BTreeSet::from([99]);
    let rows = [
        (
            RunForm {
                preset_index: CUSTOM_PRESET_INDEX,
                weight_windowing: "x",
                ..vary
            },
            None,
            parse_optimize_weights("x", "1.0", "1.0", 0.0, 0.0, false).unwrap_err(),
        ),
        (
            RunForm {
                budget_text: "x",
                ..vary
            },
            None,
            parse_budget("x").unwrap_err(),
        ),
        (
            RunForm {
                seed_text: "1.5",
                ..vary
            },
            None,
            parse_seed("1.5").unwrap_err(),
        ),
        (
            vary,
            Some(&missing),
            "A selected tier is missing. Select tiers from the current design.".to_string(),
        ),
    ];
    for (form, only, expected) in rows {
        let error = read_run_form(&design, &form, only).expect_err("refused");
        assert_eq!(error, expected);
        assert!(!error.starts_with("Cannot measure hinges."), "{error}");
    }
}
