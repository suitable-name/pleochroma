//! Tests of what a Paths view keeps between runs: the form values read from the controls, the
//! progress of a run, the run cache, the levels and breadcrumb, the dismissed set and the
//! selection, and the one call of the engine's entry points.

use super::{brilliant, crown_at, culet_params, measured_figures, path_of, result_of};
use crate::{
    EditorSession,
    explore_view::{
        BaseKind, BaseRows, BlockChoice, RockLayer, RunSize, Switches, TiltRating, WeaknessRowView,
        is_stale, text::SHOW_LAYER_TEXT, without_links,
        form::run_material,
        observations::{announces_finished, has_measured_base, is_complete_run, was_cancelled},
        session::{
            BREADCRUMB_SEPARATOR, CachedRun, FormValues, Level, MAX_STORED_RUNS, Origin, RunCache,
            RunProgress, ancestry_key, breadcrumb_text, form_from_values, further_allowed,
            join_titles, level_is_of_open_document, move_selection, own_counts, parse_count,
            run_paths, selection_after_dismiss, selection_after_restore, stage_code,
            unhidden_positions, visible_indices,
        },
    },
    optimize_view::prepare_optimize_material,
    test_support::{ms, one_tier, push_step},
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    History, MaterialSelection,
    explore::{
        ExploreConfig, ExploreHooks, ExploreOptions, ExploreProgress, ExploreRun, ExploreStage,
        PathId, ScoredOn, WeaknessKind, explore_design_with, explore_further_run,
        score::LocalScorer,
    },
};
use std::{collections::BTreeSet, rc::Rc};

#[test]
fn a_run_is_announced_when_it_has_an_answer() {
    let one = || vec![path_of(1, culet_params(), WeaknessKind::DarkPocket)];
    for (paths, stopped_early, announced) in [
        (one(), false, true),
        (Vec::new(), false, true),
        (one(), true, true),
        (Vec::new(), true, false),
    ] {
        let mut result = result_of(paths, Vec::new());
        result.stopped_early = stopped_early;
        assert_eq!(
            announces_finished(&result),
            announced,
            "{} paths, stopped {stopped_early}",
            result.paths.len()
        );
    }
}

#[test]
fn the_base_of_a_level_is_named_for_what_it_is() {
    let mut session = EditorSession::with_history(brilliant(), History::new());
    let a = session.current_design_id();
    let at_a = Origin::of(&session);
    session.nudge_angles(&[2], 0.5, ms(0)).unwrap().unwrap();
    let b = session.current_design_id();
    session.undo().unwrap().unwrap();
    let c = session.current_design_id();
    let one = [Level::new((), "", at_a.clone())];
    let two = [
        Level::new((), "", at_a.clone()),
        Level::new((), "Culet facets", at_a),
    ];
    let none: [Level<()>; 0] = [];
    for (levels, open, kind, stale) in [
        (&one[..], Some(&a), BaseKind::Open, false),
        (&one[..], Some(&b), BaseKind::AtTheRun, true),
        (&one[..], Some(&c), BaseKind::Open, false),
        (&two[..], Some(&a), BaseKind::PathBefore, false),
        (&two[..], Some(&b), BaseKind::PathBefore, true),
        (&one[..], None, BaseKind::Open, false),
        (&two[..], None, BaseKind::PathBefore, false),
        (&none[..], Some(&a), BaseKind::Open, false),
    ] {
        assert_eq!(BaseKind::of(levels, open), kind, "{} {open:?}", levels.len());
        assert_eq!(is_stale(levels, open), stale, "{} {open:?}", levels.len());
    }
    for (kind, label, name, column, title, hover) in [
        (
            BaseKind::Open,
            "Your design",
            "your design",
            "YOUR DESIGN",
            "Your design now",
            "Your design, rocked 10\u{b0}",
        ),
        (
            BaseKind::AtTheRun,
            "Your design at the run",
            "your design at the run",
            "AT THE RUN",
            "Your design at the run",
            "Your design at the run, rocked 10\u{b0}",
        ),
        (
            BaseKind::PathBefore,
            "The path before",
            "the path before",
            "PATH BEFORE",
            "The path before: Culet facets",
            "The path before, rocked 10\u{b0}",
        ),
    ] {
        assert_eq!(kind.label(), label);
        assert_eq!(kind.name(), name);
        assert_eq!(kind.column(), column);
        assert_eq!(kind.tile_title("Culet facets"), title);
        assert_eq!(kind.hover_label(), hover);
    }
}

#[test]
fn the_rows_of_a_base_come_from_the_right_stone() {
    for (kind, has_look, rows) in [
        (BaseKind::Open, true, BaseRows::OfLevel),
        (BaseKind::Open, false, BaseRows::OfLevel),
        (BaseKind::PathBefore, true, BaseRows::OfLevelWithoutLinks),
        (BaseKind::PathBefore, false, BaseRows::OfLevelWithoutLinks),
        (BaseKind::AtTheRun, true, BaseRows::OfLook),
        (BaseKind::AtTheRun, false, BaseRows::Missing),
    ] {
        assert_eq!(kind.rows(has_look), rows, "{kind:?} {has_look}");
    }
    let row = WeaknessRowView {
        code: "S3".to_owned(),
        sentence: "A sentence.".to_owned(),
        tooltip: "1.0".to_owned(),
        severity: 0.5,
        reported_only: false,
        link: SHOW_LAYER_TEXT.to_owned(),
        layer: RockLayer::ViewerReflection,
    };
    let plain = WeaknessRowView {
        link: String::new(),
        layer: RockLayer::None,
        ..row.clone()
    };
    assert_eq!(without_links(&[row]), vec![plain]);
    assert_eq!(without_links(&[]), Vec::new());
}

#[test]
fn an_empty_run_card_field_stands_for_the_sizes_own_number() {
    let quick = ("8", "0", "1");
    let standard = ("20", "60", "3");
    let thorough = ("40", "150", "5");
    for (size, wanted) in [
        (0, quick),
        (1, standard),
        (2, thorough),
        (-1, standard),
        (3, standard),
    ] {
        let own = own_counts(size);
        assert_eq!(
            (own.seeds.as_str(), own.refine.as_str(), own.steps.as_str()),
            wanted,
            "size {size}"
        );
        let form = form_from_values(&FormValues {
            size,
            tilt_rating: 0,
            switches: Switches::ALL_ON,
            block: 0,
            max_paths: 8,
            seeds_text: String::new(),
            refine_text: String::new(),
            steps_text: String::new(),
            seed_text: String::new(),
        })
        .expect("four empty fields are readable");
        assert_eq!(own.seeds, form.seeds_per_family.to_string());
        assert_eq!(own.refine, form.refine_evaluations.to_string());
        assert_eq!(own.steps, form.steps.to_string());
    }
}

/// A stored run as the cache sees it: its key.
#[derive(Debug)]
struct Stored {
    key: u64,
}

impl CachedRun for Stored {
    fn cache_key(&self) -> u64 {
        self.key
    }
}

/// A stored run under `key`.
fn stored(key: u64) -> Rc<Stored> {
    Rc::new(Stored { key })
}

/// An origin in a fresh document.
fn origin() -> Origin {
    Origin::of(&one_tier())
}

/// A form as the model's defaults hold it.
fn defaults() -> FormValues {
    FormValues {
        size: 1,
        tilt_rating: 0,
        switches: Switches::ALL_ON,
        block: 0,
        max_paths: 8,
        seeds_text: String::new(),
        refine_text: String::new(),
        steps_text: String::new(),
        seed_text: String::new(),
    }
}

// --- the form ---

#[test]
fn an_empty_field_reads_as_the_size_own_number() {
    assert_eq!(parse_count("", 20, 1, 200, "Seeds per Move"), Ok(20));
    assert_eq!(parse_count("  ", 20, 1, 200, "Seeds per Move"), Ok(20));
}

#[test]
fn a_typed_count_must_be_a_whole_number_in_range() {
    assert_eq!(parse_count(" 12 ", 20, 1, 200, "Seeds per Move"), Ok(12));
    assert!(parse_count("abc", 20, 1, 200, "Seeds per Move").is_err());
    assert!(parse_count("-3", 20, 1, 200, "Seeds per Move").is_err());
    assert!(parse_count("0", 20, 1, 200, "Seeds per Move").is_err());
    assert!(parse_count("201", 20, 1, 200, "Seeds per Move").is_err());
    let message = parse_count("x", 0, 0, 5, "Paths Seed").unwrap_err();
    assert!(message.contains("Paths Seed"), "{message}");
}

#[test]
fn the_default_form_is_the_standard_run() {
    let form = form_from_values(&defaults()).expect("the defaults read");
    assert_eq!(form.size, RunSize::Standard);
    assert_eq!(form.tilt_rating, TiltRating::Narrow);
    assert_eq!(form.block, BlockChoice::Whole);
    assert!(!form.hidden_in_use());
    let own = u32::try_from(RunSize::Standard.budget().seeds_per_family).expect("small");
    assert_eq!(form.seeds_per_family, own);
}

#[test]
fn the_three_text_fields_reach_the_run() {
    let values = FormValues {
        seeds_text: "7".to_owned(),
        refine_text: "0".to_owned(),
        seed_text: "42".to_owned(),
        tilt_rating: 1,
        block: 2,
        ..defaults()
    };
    let form = form_from_values(&values).expect("typed values read");
    assert_eq!(form.seeds_per_family, 7);
    assert_eq!(form.refine_evaluations, 0);
    assert_eq!(form.seed, 42);
    assert_eq!(form.tilt_rating, TiltRating::Wide);
    assert_eq!(form.block, BlockChoice::CrownOnly);
    assert!(form.hidden_in_use());
}

#[test]
fn a_bad_field_is_refused_by_name() {
    let values = FormValues {
        refine_text: "many".to_owned(),
        ..defaults()
    };
    assert!(
        form_from_values(&values)
            .unwrap_err()
            .contains("Refine Steps")
    );
}

#[test]
fn the_steps_field_reads_as_the_size_own_or_as_typed() {
    let own = form_from_values(&defaults()).expect("the defaults read");
    let standard = u32::try_from(RunSize::Standard.budget().steps).expect("small");
    assert_eq!(own.steps, standard);
    let typed = FormValues {
        steps_text: "5".to_owned(),
        ..defaults()
    };
    assert_eq!(form_from_values(&typed).expect("5 reads").steps, 5);
    let one = FormValues {
        steps_text: " 1 ".to_owned(),
        ..defaults()
    };
    assert_eq!(form_from_values(&one).expect("1 reads").steps, 1);
}

#[test]
fn a_steps_count_outside_one_to_five_is_refused_by_name() {
    for text in ["0", "6", "many", "-1"] {
        let values = FormValues {
            steps_text: text.to_owned(),
            ..defaults()
        };
        let message = form_from_values(&values).unwrap_err();
        assert!(message.contains("Steps"), "{text}: {message}");
    }
}

// --- the stored runs ---

#[test]
fn the_cache_keeps_a_bounded_number_and_drops_the_oldest() {
    let mut cache = RunCache::default();
    assert!(cache.is_empty());
    let most = u64::try_from(MAX_STORED_RUNS).expect("small");
    for key in 0..(most + 2) {
        cache.insert(stored(key));
    }
    assert_eq!(cache.len(), MAX_STORED_RUNS);
    assert!(!cache.is_empty());
    assert!(cache.get(0).is_none());
    assert!(cache.get(1).is_none());
    assert!(cache.get(2).is_some());
}

#[test]
fn a_run_with_the_same_key_replaces_the_stored_one() {
    let mut cache = RunCache::default();
    cache.insert(stored(7));
    cache.insert(stored(7));
    assert_eq!(cache.len(), 1);
}

// --- the origin of a level ---

#[test]
fn explore_further_goes_on_only_from_the_open_designs_origin() {
    let mut session = one_tier();
    let level = Origin::of(&session);
    assert!(further_allowed(Some(&level), &Origin::of(&session)));
    push_step(&mut session);
    assert!(!further_allowed(Some(&level), &Origin::of(&session)));
    session.undo().unwrap().unwrap();
    let undone = Origin::of(&session);
    assert_eq!(undone.generation, level.generation + 2);
    assert!(further_allowed(Some(&level), &undone));
    session.replace_with(one_tier());
    assert!(!further_allowed(Some(&level), &Origin::of(&session)));
    assert!(!further_allowed(None, &undone));
}

#[test]
fn a_card_is_filed_only_under_the_document_it_was_made_for() {
    let mut session = one_tier();
    let level = Origin::of(&session);
    assert!(level_is_of_open_document(Some(&level), Some(&Origin::of(&session))));
    push_step(&mut session);
    assert!(level_is_of_open_document(Some(&level), Some(&Origin::of(&session))));
    session.undo().unwrap().unwrap();
    assert!(level_is_of_open_document(Some(&level), Some(&Origin::of(&session))));
    session.replace_with(one_tier());
    assert!(!level_is_of_open_document(Some(&level), Some(&Origin::of(&session))));
    assert!(!level_is_of_open_document(Some(&level), None));
    assert!(!level_is_of_open_document(None, Some(&level)));
}

// --- the breadcrumb, the dismissed set, the selection ---

#[test]
fn showing_the_dismissed_cards_keeps_the_selected_path() {
    let all = [10_u32, 11, 12, 13];
    let shown = [10_u32, 12, 13];
    assert_eq!(
        selection_after_restore(&shown, &all, 1),
        2,
        "path 12 moves from second to third"
    );
    assert_eq!(selection_after_restore(&shown, &all, 0), 0);
    assert_eq!(
        selection_after_restore(&shown, &all, -1),
        -1,
        "no selection stays none"
    );
}

#[test]
fn dismissing_an_earlier_card_keeps_the_selected_path() {
    let shown = [10_u32, 11, 12, 13];
    assert_eq!(
        selection_after_dismiss(&shown, 2, 10),
        1,
        "path 12 is now second"
    );
    assert_eq!(
        selection_after_dismiss(&shown, 2, 13),
        2,
        "a later card changes nothing"
    );
    assert_eq!(
        selection_after_dismiss(&shown, 2, 12),
        2,
        "the card after it moves in"
    );
    assert_eq!(
        selection_after_dismiss(&shown, 3, 13),
        2,
        "the last one clamps"
    );
    assert_eq!(
        selection_after_dismiss(&shown, -1, 11),
        -1,
        "no selection stays none"
    );
}

#[test]
fn the_breadcrumb_is_empty_for_one_level_and_joins_the_rest() {
    let first = Level::new(stored(1), "", origin());
    assert_eq!(breadcrumb_text(std::slice::from_ref(&first)), "");
    let chain = vec![
        first,
        Level::new(stored(2), "Culet facets", origin()),
        Level::new(stored(3), "Table", origin()),
    ];
    assert_eq!(
        breadcrumb_text(&chain),
        "Culet facets \u{25b8} Table".to_owned()
    );
    assert_eq!(join_titles(["a", "b"].into_iter()), "a \u{25b8} b");
    assert_eq!(BREADCRUMB_SEPARATOR, " \u{25b8} ");
}

#[test]
fn dismissed_paths_leave_the_visible_list_in_order() {
    let dismissed: BTreeSet<u32> = [11, 13].into_iter().collect();
    let visible = unhidden_positions([10_u32, 11, 12, 13, 14].into_iter(), &dismissed);
    assert_eq!(visible, vec![0, 2, 4]);
    assert_eq!(
        unhidden_positions([1_u32, 2].into_iter(), &BTreeSet::new()),
        vec![0, 1]
    );
}

#[test]
fn visible_indices_lists_the_positions_of_the_paths_that_stay() {
    let result = result_of(
        vec![
            path_of(10, culet_params(), WeaknessKind::Static),
            path_of(11, culet_params(), WeaknessKind::Static),
            path_of(12, culet_params(), WeaknessKind::Static),
        ],
        Vec::new(),
    );
    let dismissed: BTreeSet<u32> = BTreeSet::from([11]);
    assert_eq!(visible_indices(&result, &dismissed), vec![0, 2]);
    assert_eq!(visible_indices(&result, &BTreeSet::new()), vec![0, 1, 2]);
}

#[test]
fn the_selection_moves_inside_the_cards() {
    assert_eq!(move_selection(-1, 0, 1), -1);
    assert_eq!(move_selection(-1, 3, 1), 0);
    assert_eq!(move_selection(-1, 3, -1), 2);
    assert_eq!(move_selection(0, 3, 1), 1);
    assert_eq!(move_selection(2, 3, 1), 2);
    assert_eq!(move_selection(0, 3, -1), 0);
    assert_eq!(move_selection(5, 3, 0), 2);
}

// --- the progress of a run ---

fn event(stage: ExploreStage, done: usize, total: usize) -> ExploreProgress {
    ExploreProgress {
        stage,
        family: None,
        done,
        total,
        step: 1,
        steps: 1,
    }
}

/// An event of step `step` of `steps`.
fn at(
    step: usize,
    steps: usize,
    stage: ExploreStage,
    done: usize,
    total: usize,
) -> ExploreProgress {
    ExploreProgress {
        stage,
        family: None,
        done,
        total,
        step,
        steps,
    }
}

#[test]
fn a_count_that_arrives_late_does_not_move_the_bar_back() {
    let mut progress = RunProgress::default();
    progress.apply(event(ExploreStage::Trying, 0, 100));
    progress.apply(event(ExploreStage::Trying, 40, 100));
    progress.apply(event(ExploreStage::Trying, 38, 100));
    assert_eq!(progress.done, 40);
    assert_eq!(stage_code(ExploreStage::Trying), 2);
}

#[test]
fn a_total_that_grows_is_taken_from_the_event() {
    let mut progress = RunProgress::default();
    progress.apply(event(ExploreStage::Trying, 10, 100));
    progress.apply(event(ExploreStage::Trying, 11, 180));
    assert_eq!((progress.done, progress.total), (11, 180));
}

#[test]
fn a_new_stage_takes_its_own_count() {
    let mut progress = RunProgress::default();
    progress.apply(event(ExploreStage::Trying, 90, 100));
    progress.apply(event(ExploreStage::Refining, 1, 24));
    assert_eq!((progress.done, progress.total), (1, 24));
    assert_eq!(progress.stage, Some(ExploreStage::Refining));
}

#[test]
fn scoring_that_starts_again_at_zero_is_the_fall_back() {
    let mut progress = RunProgress::default();
    progress.apply(event(ExploreStage::Scoring, 0, 24));
    progress.apply(event(ExploreStage::Scoring, 5, 24));
    assert!(!progress.restarted);
    progress.apply(event(ExploreStage::Scoring, 0, 24));
    assert!(progress.restarted);
    assert_eq!((progress.done, progress.total), (0, 24));
    progress.apply(event(ExploreStage::Scoring, 1, 24));
    assert_eq!(progress.done, 1);
    assert!(progress.restarted, "the sentence stays until the run ends");
}

#[test]
fn the_first_scoring_event_at_zero_is_not_a_restart() {
    let mut progress = RunProgress::default();
    progress.apply(event(ExploreStage::Scoring, 0, 24));
    assert!(!progress.restarted);
    assert!(progress.as_event().is_some());
    assert!(RunProgress::default().as_event().is_none());
}

#[test]
fn a_new_step_restarts_the_count_of_the_same_stage() {
    let mut progress = RunProgress::default();
    progress.apply(at(1, 3, ExploreStage::Trying, 0, 100));
    progress.apply(at(1, 3, ExploreStage::Trying, 90, 100));
    progress.apply(at(2, 3, ExploreStage::Trying, 3, 80));
    assert_eq!((progress.step, progress.steps), (2, 3));
    assert_eq!((progress.done, progress.total), (3, 80));
    assert!(!progress.restarted);
}

#[test]
fn the_next_design_of_a_step_restarts_the_count_at_its_opening_event() {
    let mut progress = RunProgress::default();
    progress.apply(at(2, 3, ExploreStage::Trying, 0, 80));
    progress.apply(at(2, 3, ExploreStage::Trying, 60, 80));
    progress.apply(at(2, 3, ExploreStage::Trying, 0, 80));
    assert_eq!(progress.done, 0);
    assert!(
        !progress.restarted,
        "only scoring restarts mean a fall back"
    );
    progress.apply(at(2, 3, ExploreStage::Trying, 2, 80));
    assert_eq!(progress.done, 2);
}

#[test]
fn a_late_smaller_count_of_a_step_does_not_lower_it() {
    let mut progress = RunProgress::default();
    progress.apply(at(2, 3, ExploreStage::Refining, 0, 40));
    progress.apply(at(2, 3, ExploreStage::Refining, 25, 40));
    progress.apply(at(2, 3, ExploreStage::Refining, 19, 40));
    assert_eq!(progress.done, 25);
}

#[test]
fn a_scoring_restart_inside_a_step_is_the_fall_back_but_a_new_step_is_not() {
    let mut progress = RunProgress::default();
    progress.apply(at(1, 3, ExploreStage::Scoring, 0, 10));
    progress.apply(at(1, 3, ExploreStage::Scoring, 4, 10));
    progress.apply(at(2, 3, ExploreStage::Scoring, 0, 10));
    assert!(!progress.restarted);
    progress.apply(at(2, 3, ExploreStage::Scoring, 4, 10));
    progress.apply(at(2, 3, ExploreStage::Scoring, 0, 10));
    assert!(progress.restarted);
    assert_eq!(progress.done, 0);
}

#[test]
fn the_event_carries_the_step_and_the_steps_of_the_run() {
    let mut progress = RunProgress::default();
    progress.apply(at(3, 5, ExploreStage::Choosing, 1, 1));
    let event = progress.as_event().expect("an event came");
    assert_eq!((event.step, event.steps), (3, 5));
    assert_eq!(event.stage, ExploreStage::Choosing);
}

#[test]
fn a_run_of_one_step_reads_as_it_always_did() {
    let mut progress = RunProgress::default();
    assert_eq!((progress.step, progress.steps), (1, 1));
    progress.apply(event(ExploreStage::Trying, 0, 100));
    progress.apply(event(ExploreStage::Trying, 40, 100));
    progress.apply(event(ExploreStage::Trying, 38, 100));
    assert_eq!(progress.done, 40);
    let shown = progress.as_event().expect("an event came");
    assert_eq!((shown.step, shown.steps), (1, 1));
}

#[test]
fn the_progress_fraction_follows_the_stage_counts() {
    let mut progress = RunProgress::default();
    assert_eq!(progress.fraction(), 0.0, "no stage yet");
    progress.apply(event(ExploreStage::Trying, 20, 100));
    let first = progress.fraction();
    assert!((first - 0.2).abs() < 1e-6, "{first}");
    progress.apply(event(ExploreStage::Trying, 60, 100));
    let second = progress.fraction();
    assert!(second > first, "{second} is past {first}");
    assert!((second - 0.6).abs() < 1e-6, "{second}");
    progress.apply(event(ExploreStage::Refining, 10, 40));
    let restarted = progress.fraction();
    assert!((restarted - 0.25).abs() < 1e-6, "{restarted}");
    assert!(restarted < second, "a new stage restarts the bar");
    progress.apply(event(ExploreStage::Choosing, 5, 5));
    assert_eq!(progress.fraction(), 1.0);
}

// --- the run's material ---

#[test]
fn run_material_rates_the_selection_it_is_given() {
    let design = brilliant();
    let quartz = MaterialSelection {
        name: Some("Quartz".to_owned()),
        ..MaterialSelection::none()
    };
    let gem = run_material(&design, &quartz, &[]).expect("quartz resolves");
    assert_eq!(gem.name, "Quartz");
    let solved = design.solve().expect("the brilliant solves");
    let prepared =
        prepare_optimize_material(&design, &solved, &[]).expect("the design's material resolves");
    let own = run_material(&design, &design.material, &[]).expect("the design's own material");
    assert_eq!(
        own, prepared.gem,
        "the design's own selection sizes as Optimize's does"
    );
    let typed = MaterialSelection {
        refractive_index_override: Some(1.76),
        ..MaterialSelection::none()
    };
    let flat = run_material(&design, &typed, &[]).expect("the typed index resolves");
    assert_eq!(flat.name, "Custom RI 1.7600");
    assert_eq!(flat.dispersion.evaluate(400.0), 1.76);
    assert_eq!(flat.dispersion.evaluate(700.0), 1.76);
}

#[test]
fn paths_can_still_rate_an_unspecified_selection_by_schedule() {
    let mut design = brilliant();
    design.material.name = Some("Diamond".to_owned());
    design.meta.refractive_index = 1.54;
    let gem = run_material(&design, &MaterialSelection::none(), &[]).expect("schedule match");
    assert_eq!(gem.name, "Quartz");
}

#[test]
fn run_material_names_a_material_that_is_not_in_the_catalog() {
    let design = brilliant();
    let missing = MaterialSelection {
        name: Some("Unobtainium".to_owned()),
        ..MaterialSelection::none()
    };
    let problem = run_material(&design, &missing, &[]).unwrap_err();
    assert!(problem.contains("Unobtainium"), "{problem}");
    assert!(problem.contains("not in the library"), "{problem}");
}

// --- the run ---

/// Fails when an Explore Further is filed under the key of a fresh
/// run of the same design, or when two histories that reach it share one key.
#[test]
fn an_extension_has_a_key_of_its_own_history() {
    let path = path_of(1, culet_params(), WeaknessKind::DarkPocket);
    let mut other_history = path.clone();
    other_history.chain.push(culet_params());
    let mut other_parent = path.clone();
    other_parent.id = PathId(2);

    assert_eq!(ancestry_key(7, None), 7, "a fresh run keeps its key");
    let extension = ancestry_key(7, Some(&path));
    assert_ne!(extension, 7);
    assert_eq!(extension, ancestry_key(7, Some(&path)));
    assert_ne!(extension, ancestry_key(7, Some(&other_history)));
    assert_ne!(extension, ancestry_key(7, Some(&other_parent)));
    assert_ne!(extension, ancestry_key(8, Some(&path)));
}

/// Fails when a stopped run counts as complete.
#[test]
fn only_a_fully_evaluated_run_is_complete() {
    let mut result = result_of(Vec::new(), Vec::new());
    result.stopped_early = false;
    result.observations.finalist_batches.clear();
    assert!(is_complete_run(&result));
    result.stopped_early = true;
    assert!(!is_complete_run(&result));
}

#[test]
fn only_the_callers_stop_is_a_cancel() {
    use pleochroma::observation::{ObservationReason, ObservationStatus};

    for (status, cancel) in [
        (
            ObservationStatus::Cancelled(ObservationReason::CallerStopped),
            true,
        ),
        (
            ObservationStatus::Cancelled(ObservationReason::PartialCoverage),
            false,
        ),
        (
            ObservationStatus::Unavailable(ObservationReason::CallerStopped),
            false,
        ),
        (
            ObservationStatus::Failed(ObservationReason::SolverFailed),
            false,
        ),
        (ObservationStatus::Measured, false),
    ] {
        assert_eq!(was_cancelled(status), cancel, "{status:?}");
    }
}

#[test]
fn run_paths_runs_the_design_or_explores_further_from_its_path() {
    let design = brilliant();
    let material = GemMaterial::diamond();
    let mut config = ExploreConfig::quick(7);
    config.max_lanes = Some(1);
    let options = ExploreOptions {
        families: Some(BTreeSet::new()),
        ..ExploreOptions::default()
    };
    let hooks = ExploreHooks::none();
    let run = ExploreRun {
        config: &config,
        options: &options,
        extra: &[],
        hooks: &hooks,
        scorer: &LocalScorer,
        specific_gravity: None,
    };
    let direct = run_paths(&design, &material, None, &run).expect("a design run always answers");
    assert!(has_measured_base(&direct));
    assert_eq!(direct.scored_on, ScoredOn::ThisComputer);
    assert_eq!(
        direct,
        explore_design_with(&design, &material, None, &config, &options, &[], &hooks)
    );
    let mut path = path_of(10, culet_params(), WeaknessKind::Static);
    path.design = crown_at(37.0);
    // A further run reads the path's figures as a measured observation: they must be complete.
    path.figures = measured_figures();
    let earlier = result_of(vec![path], Vec::new());
    let continued = run_paths(&design, &material, Some((&earlier, PathId(10))), &run)
        .expect("the path is in the earlier result");
    assert!(has_measured_base(&continued));
    assert_eq!(
        continued,
        explore_further_run(&earlier, PathId(10), &material, &run)
            .expect("the path is in the earlier result")
    );
    assert_ne!(
        continued, direct,
        "the further run senses the path's design, not the open design"
    );
    assert!(
        run_paths(&design, &material, Some((&earlier, PathId(99))), &run).is_none(),
        "a path that is not in the earlier result has no run"
    );
}
