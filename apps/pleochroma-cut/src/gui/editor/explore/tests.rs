//! Tests of the pure parts of the Paths glue: the mapping of the view types, the form, the stored
//! runs, the breadcrumb, the dismissed filter, the selection and the progress of a run.

use super::{
    pictures::pose_camera,
    rows::{badge, card, chip, direction_of, figure_row, sheet_row, step_row, tried_row},
    state::{
        FormValues, Level, MAX_STORED_RUNS, RunCache, RunProgress, StoredRun, breadcrumb_text,
        form_from_values, join_titles, move_selection, parse_count, stage_code, unhidden_positions,
    },
    view::run_card_summary,
};
use pleochroma::color::metrics::{PatternFigures, TiltMeans, TiltWindow};
use pleochroma_cut_core::explore::{
    BaseSummary, EXPLORE_MODEL_VERSION, ExploreProgress, ExploreResult, ExploreStage, GirdleState,
    MoveFamily, PathFigures, ScoredOn, ShapeFigures, TableUpFigures, TriedSummary,
};
use pleochroma_editor::{
    explore_view::{
        BadgeTone, BadgeView, BlockChoice, CardView, ChipView, FigureRowView, RunSize,
        SheetChangeRowView, SheetChangeTag, StepRowView, TiltRating, TriedRowView,
    },
    live_deltas::DeltaTone,
};
use std::{collections::BTreeSet, sync::Arc};

/// A form as the model's defaults hold it.
fn defaults() -> FormValues {
    FormValues {
        size: 1,
        tilt_rating: 0,
        add_facets: true,
        remove_or_merge: true,
        change_table_and_crown: true,
        keep_outline: true,
        keep_meet_points: true,
        block: 0,
        max_paths: 8,
        seeds_text: String::new(),
        refine_text: String::new(),
        steps_text: String::new(),
        seed_text: String::new(),
    }
}

/// Figures of some stone; the numbers mean nothing.
fn figures() -> PathFigures {
    PathFigures {
        table_up: TableUpFigures {
            brilliance_pct: 80.0,
            fire_index: 1.0,
            scintillation_pct: 50.0,
            windowing_pct: 5.0,
            extinction_pct: 5.0,
            doubling_arcmin: 0.0,
            aset: None,
            fire_and_scintillation_measured: true,
        },
        pattern: PatternFigures::default(),
        pattern_second_grid: PatternFigures::default(),
        dark_pocket_pct: 0.0,
        small_tilt_windowing_pct: None,
        tilt: TiltWindow {
            max_tilt_deg: 30,
            axes: Vec::new(),
        },
        tilt_means: TiltMeans {
            brilliance: 70.0,
            windowing: 10.0,
            extinction: 10.0,
        },
        tilt_rating_range_deg: 30,
        shape: ShapeFigures {
            volumetric_yield: None,
            carat_weight: None,
            depth_pct: None,
            table_width_pct: None,
            crown_height_pct: None,
            pavilion_depth_pct: None,
            girdle_thickness_pct: None,
            facet_count: 40,
            tier_count: 8,
            smallest_facet_area_w2: None,
            smallest_facet_mm: None,
        },
    }
}

/// A result without paths.
fn result() -> ExploreResult {
    ExploreResult {
        base: BaseSummary {
            figures: figures(),
            floating: Vec::new(),
            girdle: GirdleState::None,
            tier_count: 8,
            facet_count: 40,
        },
        weaknesses: Vec::new(),
        paths: Vec::new(),
        tried: TriedSummary::default(),
        stopped_early: false,
        model_version: EXPLORE_MODEL_VERSION,
        tilt_rating_range_deg: 30,
        scored_on: ScoredOn::ThisComputer,
    }
}

/// A stored run under `key`.
fn stored(key: u64) -> Arc<StoredRun> {
    Arc::new(StoredRun {
        key,
        result: Arc::new(result()),
        design: Arc::new(pleochroma_editor::EditorSession::fresh().design),
        material: Arc::new(pleochroma::optics::materials::GemMaterial::diamond()),
        size_label: "Standard",
        light: std::sync::Mutex::new(None),
    })
}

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

#[test]
fn the_run_card_summary_names_the_steps_after_the_refine_steps() {
    let values = FormValues {
        steps_text: "4".to_owned(),
        seed_text: "9".to_owned(),
        ..defaults()
    };
    let form = form_from_values(&values).expect("typed values read");
    let summary = run_card_summary(&form);
    assert!(
        summary.contains("refine steps \u{b7} 4 steps \u{b7} seed 9"),
        "{summary}"
    );
    assert!(summary.starts_with("8 paths"), "{summary}");
}

// --- the stored runs ---

#[test]
fn the_cache_keeps_a_bounded_number_and_drops_the_oldest() {
    let mut cache = RunCache::default();
    let most = u64::try_from(MAX_STORED_RUNS).expect("small");
    for key in 0..(most + 2) {
        cache.insert(stored(key));
    }
    assert_eq!(cache.len(), MAX_STORED_RUNS);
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

// --- the breadcrumb, the dismissed set, the selection ---

#[test]
fn the_breadcrumb_is_empty_for_one_level_and_joins_the_rest() {
    let first = Level::new(stored(1), "");
    assert_eq!(breadcrumb_text(std::slice::from_ref(&first)), "");
    let chain = vec![
        first,
        Level::new(stored(2), "Culet facets"),
        Level::new(stored(3), "Table"),
    ];
    assert_eq!(
        breadcrumb_text(&chain),
        "Culet facets \u{25b8} Table".to_owned()
    );
    assert_eq!(join_titles(["a", "b"].into_iter()), "a \u{25b8} b");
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

// --- the mapping of the view types ---

#[test]
fn a_chip_keeps_its_strings_and_reads_its_arrow_off_the_change() {
    let view = ChipView {
        label: "Center reflection".to_owned(),
        value: "6 %".to_owned(),
        change: "\u{2212}21".to_owned(),
        text: "Center reflection 6 % \u{2212}21".to_owned(),
        tone: DeltaTone::Better,
        tooltip: "t".to_owned(),
    };
    let mapped = chip(&view);
    assert_eq!(mapped.label.as_str(), "Center reflection");
    assert_eq!(mapped.text.as_str(), "Center reflection 6 % \u{2212}21");
    assert_eq!(mapped.tone, 1);
    assert_eq!(mapped.direction, -1);
    assert_eq!(direction_of("+0.4"), 1);
    assert_eq!(direction_of("same"), 0);
    assert_eq!(direction_of(""), 0);
}

#[test]
fn a_badge_carries_its_tone_code() {
    let mapped = badge(&BadgeView {
        text: "Meet-point".to_owned(),
        tone: BadgeTone::Good,
        tooltip: String::new(),
    });
    assert_eq!(mapped.text.as_str(), "Meet-point");
    assert_eq!(mapped.tone, 1);
}

#[test]
fn a_card_maps_field_by_field() {
    let view = CardView {
        id: 4,
        title: "Culet facets".to_owned(),
        addresses: "Addresses: x".to_owned(),
        sentence: "Adds facets.".to_owned(),
        status_line: "Cuts to meet points.".to_owned(),
        badges: vec![BadgeView {
            text: "+5 facets".to_owned(),
            tone: BadgeTone::Warning,
            tooltip: String::new(),
        }],
        chips: Vec::new(),
        angles_only: true,
        has_warning: true,
        rocked_axis: 2,
        rocked_tilt_deg: -10,
        steps: 3,
    };
    let mapped = card(&view);
    assert_eq!(mapped.id, 4);
    assert_eq!(mapped.title.as_str(), "Culet facets");
    assert!(mapped.angles_only && mapped.has_warning);
    assert_eq!((mapped.rocked_axis, mapped.rocked_tilt_deg), (2, -10));
    assert_eq!(mapped.steps, 3);
    assert_eq!(slint::Model::row_count(&mapped.badges), 1);
}

#[test]
fn a_step_row_maps_number_phrase_chips_and_last() {
    let chip_view = ChipView {
        label: "Brilliance".to_owned(),
        value: "84.1".to_owned(),
        change: "\u{2212}0.8".to_owned(),
        text: "Brilliance 84.1 \u{2212}0.8".to_owned(),
        tone: DeltaTone::Worse,
        tooltip: String::new(),
    };
    let view = StepRowView {
        number: 2,
        phrase: "Smaller table".to_owned(),
        chips: vec![chip_view],
        last: true,
    };
    let mapped = step_row(&view);
    assert_eq!(mapped.number, 2);
    assert_eq!(mapped.phrase.as_str(), "Smaller table");
    assert!(mapped.last);
    assert_eq!(slint::Model::row_count(&mapped.chips), 1);
    let first = slint::Model::row_data(&mapped.chips, 0).expect("one chip");
    assert_eq!((first.tone, first.direction), (2, -1));
    let open = step_row(&StepRowView {
        number: 1,
        phrase: "Culet facets".to_owned(),
        chips: Vec::new(),
        last: false,
    });
    assert!(!open.last);
    assert_eq!(slint::Model::row_count(&open.chips), 0);
}

#[test]
fn the_detail_rows_map_field_by_field() {
    let row = figure_row(&FigureRowView {
        label: "Brilliance".to_owned(),
        base: "80.0".to_owned(),
        path: "79.2".to_owned(),
        change: "\u{2212}0.8".to_owned(),
        tone: DeltaTone::Worse,
        tooltip: String::new(),
    });
    assert_eq!((row.label.as_str(), row.tone), ("Brilliance", 2));
    let sheet = sheet_row(&SheetChangeRowView {
        tag: SheetChangeTag::Changed,
        order: 3,
        code: "P4".to_owned(),
        name: "Pavilion".to_owned(),
        from: "40.75\u{b0} 0".to_owned(),
        to: "41.00\u{b0} 0".to_owned(),
        meets: "Meet P1".to_owned(),
    });
    assert_eq!(
        (sheet.tag.as_str(), sheet.order, sheet.code.as_str()),
        ("Changed", 3, "P4")
    );
    let tried = tried_row(&TriedRowView {
        family: "Girdle facets".to_owned(),
        tried: false,
        text: "not tried, Keep the Outline is on".to_owned(),
    });
    assert!(!tried.tried);
}

// --- the picture pose ---

#[test]
fn the_rocked_camera_looks_from_the_other_side_for_a_negative_tilt() {
    let (yaw_up, pitch_up) = pose_camera(1, 10);
    let (yaw_down, pitch_down) = pose_camera(1, -10);
    assert!((pitch_up - 80.0_f32.to_radians()).abs() < 1e-6);
    assert!((pitch_down - pitch_up).abs() < 1e-6);
    assert!((yaw_up - 45.0_f32.to_radians()).abs() < 1e-6);
    assert!((yaw_down - 225.0_f32.to_radians()).abs() < 1e-6);
    let (_, face_pitch) = pose_camera(0, 0);
    assert!((face_pitch - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    for (axis, azimuth) in pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG
        .iter()
        .enumerate()
    {
        for tilt in [-10, 0, 10] {
            let expected = pleochroma::color::metrics::small_tilt::small_tilt_camera(
                *azimuth,
                f32::from(i16::try_from(tilt).unwrap_or(0)),
            );
            assert_eq!(
                pose_camera(u32::try_from(axis).unwrap_or(0), tilt),
                expected
            );
        }
    }
    assert_eq!(MoveFamily::Culet.code(), "M1");
}
