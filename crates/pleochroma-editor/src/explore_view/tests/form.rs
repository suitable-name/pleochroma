//! The run form: the round trip to the core's request, the labels and the estimate.

use crate::explore_view::form::{
    BlockChoice, NO_RATE_TEXT, RunForm, RunSize, Switch, TiltRating, estimate_text, measured_rate,
    size_details, size_hints,
};
use pleochroma::geometry::meet_solver::Block;
use pleochroma_cut_core::explore::{ExploreBudget, ExploreConfig, ExploreOptions};

#[test]
fn the_default_form_is_the_default_run() {
    let form = RunForm::default();
    let config = form.config();
    assert_eq!(config.budget, ExploreBudget::standard());
    assert_eq!(config.max_paths, 8);
    assert_eq!(config.tilt_rating_range_deg, 30);
    assert_eq!(config, ExploreConfig::standard(0));
    assert_eq!(form.options(), ExploreOptions::default());
    assert!(!form.hidden_in_use());
}

#[test]
fn every_control_reaches_the_request() {
    let mut form = RunForm::new(RunSize::Quick);
    form.tilt_rating = TiltRating::Wide;
    form.switches.set(Switch::AddFacets, false);
    form.switches.set(Switch::KeepOutline, false);
    form.block = BlockChoice::PavilionOnly;
    form.max_paths = 99;
    form.seeds_per_family = 5;
    form.refine_evaluations = 7;
    form.seed = 42;
    let config = form.config();
    assert_eq!(config.seed, 42);
    assert_eq!(config.max_paths, 10, "ten is the most");
    assert_eq!(config.tilt_rating_range_deg, 90);
    assert_eq!(config.budget.seeds_per_family, 5);
    assert_eq!(config.budget.refine_evaluations, 7);
    assert_eq!(
        config.budget.total_units,
        ExploreBudget::quick().total_units
    );
    let options = form.options();
    assert!(
        !options.switches.is_on(Switch::AddFacets) && !options.switches.is_on(Switch::KeepOutline)
    );
    assert!(
        options.switches.is_on(Switch::RemoveOrMerge)
            && options.switches.is_on(Switch::KeepMeetPoints)
    );
    assert_eq!(options.block, Some(Block::Pavilion));
    assert!(form.hidden_in_use());
    form.max_paths = 1;
    assert_eq!(form.config().max_paths, 3, "three is the fewest");
}

#[test]
fn a_new_size_resets_the_run_card() {
    let mut form = RunForm::new(RunSize::Quick);
    form.seeds_per_family = 3;
    let form = form.with_size(RunSize::Thorough);
    assert_eq!(form.seeds_per_family, 40);
    assert_eq!(form.refine_evaluations, 150);
    assert_eq!(RunSize::from_index(1), Some(RunSize::Standard));
    assert_eq!(RunSize::from_index(3), None);
}

#[test]
fn the_labels_are_exact() {
    assert_eq!(RunSize::Quick.detail_line(), "About 50 designs");
    // Standard: 288 gate checks and (6 + 4) carried designs x 12 families x 8 seeds = 960 more.
    assert_eq!(RunSize::Standard.detail_line(), "About 1250 designs");
    // Thorough: 552 gate checks and (8 + 6 + 4 + 2) x 12 x 12 = 2,880 more.
    assert_eq!(RunSize::Thorough.detail_line(), "About 3430 designs");
    assert_eq!(TiltRating::Narrow.label(), "\u{b1}30\u{b0}");
    assert_eq!(TiltRating::Wide.label(), "\u{b1}90\u{b0} (all tilts)");
    let mut form = RunForm::default();
    assert_eq!(form.changes_summary(), "all changes allowed");
    assert_eq!(form.run_summary(), "Standard");
    form.tilt_rating = TiltRating::Wide;
    assert_eq!(
        form.run_summary(),
        "Standard \u{b7} tilt rated to \u{b1}90\u{b0}"
    );
    form.switches.set(Switch::KeepOutline, false);
    form.block = BlockChoice::CrownOnly;
    assert_eq!(form.changes_summary(), "Outline may change, crown only");
}

#[test]
fn the_titles_and_summaries_keep_their_words() {
    let mut form = RunForm::new(RunSize::Standard);
    form.steps = 4;
    form.seed = 9;
    let summary = form.run_card_summary();
    assert!(summary.starts_with("8 paths"), "{summary}");
    assert!(
        summary.contains("refine steps \u{b7} 4 steps \u{b7} seed 9"),
        "{summary}"
    );
}

#[test]
fn the_size_tiles_state_the_designs_the_estimate_states() {
    let details = size_details();
    assert_eq!(
        details,
        [
            "About 50 designs",
            "About 1250 designs",
            "About 3430 designs"
        ]
    );
    for size in RunSize::ALL {
        let estimate = estimate_text(&RunForm::new(size).priced_budget(), 30, None);
        assert!(
            estimate.starts_with(&details[size.index()]),
            "{size:?}: {estimate}"
        );
    }
}

#[test]
fn the_size_hints_agree_with_the_budgets() {
    let texts = [
        "Tries the most promising kinds of change, one change per path, and refines nothing.",
        "Paths of up to three changes. The promising ones are refined a little.",
        "Paths of up to five changes, with more tries and more refinement.",
    ];
    let words = [(1, "one change"), (3, "three changes"), (5, "five changes")];
    for size in RunSize::ALL {
        let at = size.index();
        let (hint, budget) = (size.hint(), size.budget());
        assert_eq!(hint, texts[at]);
        assert_eq!(size_hints()[at], hint);
        let (steps, phrase) = words[at];
        assert_eq!(budget.steps, steps, "{size:?}");
        assert!(hint.contains(phrase), "{hint}");
        assert_eq!(
            hint.contains("refines nothing"),
            budget.refine_evaluations == 0,
            "{size:?}"
        );
    }
}

#[test]
fn the_estimate_comes_from_the_measured_rate() {
    let standard = ExploreBudget::standard();
    // 87,000 units at 270 units a second is 322 seconds, about five minutes.
    assert_eq!(
        estimate_text(&standard, 30, Some(270.0)),
        "About 1250 designs tried, about 5 minutes on this computer."
    );
    // The wide range costs 107,000 units: about 396 seconds, seven minutes.
    assert_eq!(
        estimate_text(&standard, 90, Some(270.0)),
        "About 1250 designs tried, about 7 minutes on this computer."
    );
    let none = estimate_text(&standard, 30, None);
    assert_eq!(none, format!("About 1250 designs tried. {NO_RATE_TEXT}"));
    assert_eq!(estimate_text(&standard, 30, Some(0.0)), none);
    assert_eq!(measured_rate(3_000, 10.0), Some(300.0));
    assert_eq!(measured_rate(3_000, 0.2), None);
}

#[test]
fn the_steps_start_at_the_size_and_a_new_size_resets_them() {
    assert_eq!(RunForm::new(RunSize::Quick).steps, 1);
    assert_eq!(RunForm::new(RunSize::Standard).steps, 3);
    assert_eq!(RunForm::new(RunSize::Thorough).steps, 5);
    let mut form = RunForm::new(RunSize::Standard);
    form.steps = 2;
    assert_eq!(form.with_size(RunSize::Thorough).steps, 5);
    assert_eq!(form.with_size(RunSize::Quick).steps, 1);
}

#[test]
fn the_steps_reach_the_budget_and_the_hidden_note() {
    let mut form = RunForm::new(RunSize::Standard);
    assert_eq!(form.budget(), ExploreBudget::standard());
    assert!(!form.hidden_in_use());
    form.steps = 5;
    assert_eq!(form.budget().steps, 5);
    assert_eq!(form.budget(), ExploreBudget::standard().with_steps(5));
    assert_eq!(form.config().budget.steps, 5);
    assert!(form.hidden_in_use(), "a changed depth is a hidden option");
    form.steps = 1;
    assert_eq!(form.budget().steps, 1);
    assert_eq!(form.budget().carry, [0, 0, 0, 0]);
    form.steps = 9;
    assert_eq!(form.budget().steps, 5, "five is the most");
}

#[test]
fn the_estimate_prices_the_steps_and_nothing_else_of_the_card() {
    let mut form = RunForm::new(RunSize::Standard);
    assert_eq!(form.priced_budget(), ExploreBudget::standard());
    form.seeds_per_family = 3;
    form.refine_evaluations = 1;
    assert_eq!(form.priced_budget(), ExploreBudget::standard());
    form.steps = 1;
    let one = form.priced_budget();
    assert_eq!(one, ExploreBudget::standard().with_steps(1));
    // One step: the 288 gate checks alone.
    assert_eq!(
        estimate_text(&one, 30, None),
        format!("About 290 designs tried. {NO_RATE_TEXT}")
    );
    // Two steps: 288 + 6 x 12 x 8 = 864 reads 860.
    let two = ExploreBudget::standard().with_steps(2);
    assert_eq!(
        estimate_text(&two, 30, None),
        format!("About 860 designs tried. {NO_RATE_TEXT}")
    );
}
