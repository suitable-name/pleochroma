//! The Optimize tab's knob fields: what they read, what they refuse and what the run takes.

use super::*;

#[test]
fn the_largest_values_convert_exactly() {
    assert_eq!(parse_budget("100000"), Ok(100_000));
    assert_eq!(parse_starts("32"), Ok(32));
    assert_eq!(parse_seed("9e15"), Ok(9_000_000_000_000_000));
    assert_eq!(MAX_BUDGET_F64, MAX_BUDGET as f64);
}

#[test]
fn the_limits_are_named_and_whole_means_close_to_a_whole_number() {
    assert_eq!(
        parse_budget("inf").unwrap_err(),
        "Budget must be a number of evaluations from 1 to 100000."
    );
    assert_eq!(
        parse_seed("1e16").unwrap_err(),
        "Seed must be a whole number from 0 to 9000000000000000."
    );
    assert_eq!(parse_starts("2.9999999999"), Ok(3));
    assert_eq!(
        parse_starts("3.0000001").unwrap_err(),
        "Starts must be a whole number from 1 to 32."
    );
    assert_eq!(parse_seed("2.9999999999"), Ok(3));
    assert_eq!(
        parse_seed("-1").unwrap_err(),
        "Seed must be a whole number from 0 to 9000000000000000."
    );
}

#[test]
fn the_budget_reads_numbers_and_arithmetic_and_a_blank_means_the_default() {
    assert_eq!(parse_budget("200"), Ok(200));
    assert_eq!(parse_budget(" 50 * 4 "), Ok(200));
    assert_eq!(parse_budget("1e3"), Ok(1000));
    assert_eq!(parse_budget(""), Ok(DEFAULT_BUDGET));
    assert_eq!(parse_budget("12.6"), Ok(13));
}

#[test]
fn a_budget_that_makes_no_sense_is_refused() {
    let message = "Budget must be a number of evaluations from 1 to 100000.";
    for bad in ["0", "-5", "1000000", "inf"] {
        assert_eq!(parse_budget(bad).unwrap_err(), message, "{bad}");
    }
    assert!(
        parse_budget("lots")
            .unwrap_err()
            .starts_with("Budget 'lots'")
    );
}

#[test]
fn the_desktop_defaults_are_eight_starts_and_a_budget_of_eight_hundred() {
    assert_eq!(DEFAULT_BUDGET, 800);
    assert_eq!(DEFAULT_STARTS, 8);
    assert_eq!(parse_budget(""), Ok(800));
    assert_eq!(parse_starts(""), Ok(8));
}

#[test]
fn the_starts_read_whole_numbers_and_arithmetic() {
    assert_eq!(parse_starts("1"), Ok(1));
    assert_eq!(parse_starts(" 2 * 4 "), Ok(8));
    assert_eq!(parse_starts("32"), Ok(MAX_STARTS));
    assert_eq!(parse_starts("3.0"), Ok(3));
    assert_eq!(parse_starts("   "), Ok(DEFAULT_STARTS));
}

#[test]
fn starts_that_make_no_sense_are_refused() {
    let message = "Starts must be a whole number from 1 to 32.";
    for bad in ["0", "-2", "2.5", "33", "inf"] {
        assert_eq!(parse_starts(bad).unwrap_err(), message, "{bad}");
    }
    assert!(
        parse_starts("many")
            .unwrap_err()
            .starts_with("Starts 'many'")
    );
}

#[test]
fn the_starts_are_carried_into_the_config_and_clamped() {
    let design = adopted();
    let run = plan(
        &design,
        &RunForm {
            starts: 6,
            ..form()
        },
    )
    .expect("builds");
    assert_eq!(run.config.starts, 6);
    let run = plan(
        &design,
        &RunForm {
            starts: 0,
            ..form()
        },
    )
    .expect("builds");
    assert_eq!(run.config.starts, 1);
    let run = plan(
        &design,
        &RunForm {
            starts: 500,
            ..form()
        },
    )
    .expect("builds");
    assert_eq!(run.config.starts, MAX_STARTS);
}

#[test]
fn the_seed_reads_whole_numbers_and_arithmetic() {
    assert_eq!(parse_seed("0"), Ok(0));
    assert_eq!(parse_seed(" 41 + 1 "), Ok(42));
    assert_eq!(parse_seed(""), Ok(0));
    assert_eq!(parse_seed("7.0"), Ok(7));
}

#[test]
fn a_seed_that_is_not_a_whole_number_is_refused() {
    for bad in ["-1", "1.5", "x", "inf", "1e300"] {
        assert!(parse_seed(bad).is_err(), "{bad}");
    }
    assert!(parse_seed("x").unwrap_err().starts_with("Seed 'x'"));
}

#[test]
fn polish_off_removes_the_polish_stage_and_the_budget_and_seed_are_carried() {
    let design = adopted();
    let run = plan(
        &design,
        &RunForm {
            toggles: default_toggles().with(Toggle::Polish, false),
            budget_text: "80",
            seed_text: "5",
            ..form()
        },
    )
    .expect("builds");
    assert_eq!(run.config.polish_start_step_deg, None);
    assert_eq!(run.config.max_evaluations, 80);
    assert_eq!(run.config.seed, 5);
    assert_eq!(run.config.lighting, CANONICAL_LIGHTING_PRESET);
    assert_ne!(
        run.config.lighting,
        pleochroma::optics::LightingPreset::RingLights
    );

    let with_polish = plan(&design, &form()).expect("builds");
    assert_eq!(
        with_polish.config.polish_start_step_deg,
        OptimizeConfig::default().polish_start_step_deg
    );
}

#[test]
fn every_plan_rates_under_the_grading_tray() {
    let design = adopted();
    let run = plan(&design, &form()).expect("builds");
    assert_eq!(run.config.lighting, CANONICAL_LIGHTING_PRESET);
    assert_eq!(run.config.lighting, crate::rating::RATING_LIGHTING);
    assert_ne!(
        run.config.lighting,
        pleochroma::optics::LightingPreset::RingLights
    );
}

#[test]
fn the_default_form_is_the_default_run() {
    let design = adopted();
    let run = plan(&design, &form()).expect("builds");
    assert_eq!(run.config.weights, ObjectiveWeights::default());
    assert_eq!(
        run.config.max_evaluations,
        OptimizeConfig::default().max_evaluations
    );
    assert_eq!(run.config.seed, 0);
}
