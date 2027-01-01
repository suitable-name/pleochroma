use super::*;
use crate::{
    compare_view::session::{CompareOrigin, CompareSession, SideInput, resolve_side_material},
    metric_deltas::{DEFAULT_DISPLAY_TILT_WINDOW_DEG, average_axis_profiles, metric_rows},
    snapshot::snapshot_summary,
};
use pleochroma::{
    color::metrics::{
        CellState, PatternCell, PatternPose, REGION_CENTER, REGION_OFF_STONE, REGION_RIM,
    },
    geometry::meet_solver::MeetConstraint,
    optics::raytracer::FacetFinish,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, MaterialSelection, PreformSpec, ScheduleMeta, TierFrosting,
};
use pleochroma_solid::preview::CameraPose;

const POSE: CameraPose = CameraPose {
    roll: 0.0,
    yaw: 0.0,
    pitch: 0.0,
    distance: 3.0,
    pan: [0.0, 0.0],
};

fn round_brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = MaterialSelection {
        name: Some("Diamond".to_string()),
        ..MaterialSelection::default()
    };
    design
}

fn steeper_crown() -> Design {
    let mut design = round_brilliant();
    let main = design
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "Crown Main")
        .expect("the standard round brilliant has a Crown Main tier");
    main.angle_deg = 37.0;
    design
}

/// The standard brilliant with every tier frosted.
fn frosted_brilliant() -> Design {
    let mut design = round_brilliant();
    for index in 0..design.tiers.len() {
        design
            .apply_edit(Edit::SetTierFrosting {
                index,
                frosting: Some(TierFrosting::Tier),
            })
            .expect("the tier exists");
    }
    design
}

/// The standard brilliant with a frosted girdle and nothing else frosted.
fn frosted_girdle_brilliant() -> Design {
    let mut design = round_brilliant();
    design.render_effects.girdle_frosted = true;
    design
}

/// A design with no scale-reference anchor at all: it cannot solve.
fn unsolvable() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 30.0,
        name: "A".to_string(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design
}

fn input(design: Design) -> SideInput {
    let material = resolve_side_material(&design, &[]);
    SideInput {
        design,
        label: "side".to_string(),
        material,
    }
}

fn session(before: Design, after: Design) -> CompareSession {
    CompareSession::build(input(before), input(after), CompareOrigin::Optimize, POSE)
}

/// Both sides of a session that has two.
fn pair(session: &CompareSession) -> (&CompareSide, &CompareSide) {
    (
        session.before.as_ref().expect("a before side"),
        session.after.as_ref().expect("an after side"),
    )
}

/// Four axes whose brilliance is `brilliance` at table up and rises with the square of the
/// tilt, so a narrower window gives a lower mean; windowing and extinction are flat.
fn profiles(brilliance: f32) -> Vec<AxisProfile> {
    (0..4)
        .map(|_| AxisProfile {
            brilliance: std::array::from_fn(|index| {
                let tilt = index as f32 - 90.0;
                tilt.mul_add(tilt * 0.001, brilliance)
            }),
            windowing: [10.0; 181],
            extinction: [20.0; 181],
            measured: true,
            extras: None,
        })
        .collect()
}

/// A metrics state whose tilt run has finished with `before` and `after` profiles.
fn finished_with(before: Vec<AxisProfile>, after: Vec<AxisProfile>) -> SessionMetrics {
    let session = session(round_brilliant(), steeper_crown());
    let mut metrics = SessionMetrics::measure(&session);
    let _request = metrics.begin_tilt(&session).expect("started");
    assert!(metrics.tilt_finished(1, &TiltOutcome::Profiles { before, after }));
    metrics
}

#[test]
fn two_solving_sides_are_measured_and_the_same_stone_twice_is_no_difference() {
    let session = session(round_brilliant(), round_brilliant());
    let metrics = SessionMetrics::measure(&session);
    let strip = metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert_eq!(strip.rows.len(), 6);
    assert_eq!(strip.rows[5].label, "Contrast");
    let zones = strip.zones.as_ref().expect("both sides carry zone shares");
    assert_eq!(zones.before, zones.after);
    assert_eq!(zones.change, "about the same");
    assert!(
        (zones.before.iter().sum::<f32>() - 100.0).abs() < 1.0,
        "the four parts fill the face"
    );
    assert_eq!(strip.summary, "No clear optical difference.");
    assert_eq!(strip.note, "");
    assert!(strip.tilt_available && !strip.tilt_running && !strip.tilt_done);
    for row in &strip.rows {
        assert_eq!(
            row.before, row.after,
            "{}: the same planes, the same figures",
            row.label
        );
    }
}

#[test]
fn a_changed_crown_angle_gives_a_different_row_set_and_some_words() {
    let session = session(round_brilliant(), steeper_crown());
    let strip = SessionMetrics::measure(&session).strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert_eq!(strip.rows.len(), 6);
    assert!(
        strip.rows.iter().any(|row| row.before != row.after),
        "a steeper crown must move at least one figure"
    );
    assert_ne!(strip.summary, "", "the change is put into words");
}

/// Figures of an unmeasured stone are NaN (`OpticalFigures`); no row, sentence or note of
/// the strip prints a NaN, and no zone row is made from them.
#[test]
fn unmeasured_figures_leave_no_nan_in_the_strip() {
    let session = session(round_brilliant(), steeper_crown());
    let mut metrics = SessionMetrics::measure(&session);
    let unmeasured = OpticalFigures {
        brilliance_pct: f32::NAN,
        windowing_pct: f32::NAN,
        extinction_pct: f32::NAN,
        fire_index: f32::NAN,
        scintillation_pct: f32::NAN,
        aset: None,
    };
    metrics.before = Some(unmeasured);
    metrics.after = Some(unmeasured);
    let strip = metrics.strip(90);
    assert_eq!(strip.rows.len(), 5, "no Contrast row without zone figures");
    assert!(strip.zones.is_none());
    let mut texts = vec![strip.summary.clone(), strip.note.clone()];
    for row in &strip.rows {
        assert_eq!(row.before, "n/a");
        texts.extend([row.before.clone(), row.after.clone(), row.change.clone()]);
    }
    for text in texts {
        assert!(!text.contains("NaN"), "NaN in the strip: {text}");
    }
}

#[test]
fn the_zones_row_is_built_from_both_sides_and_names_the_moves() {
    let session = session(round_brilliant(), steeper_crown());
    let strip = SessionMetrics::measure(&session).strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    let zones = strip.zones.expect("both sides carry zone shares");
    let figures = |side: &CompareSide| {
        figures_for(side)
            .and_then(|figures| figures.aset)
            .expect("a solving side carries zone shares")
    };
    let (before, after) = pair(&session);
    let (was, now) = (figures(before), figures(after));
    assert_eq!(zones.before, zone_parts(&was));
    assert_eq!(zones.after, zone_parts(&now));
    assert_eq!(
        zones.change,
        zones_change_display(&aset_change_text(&was, &now))
    );
}

#[test]
fn the_zone_change_uses_a_real_minus_sign_and_a_middle_dot() {
    assert_eq!(
        zones_change_display("Blue -17, Dark -15"),
        "Blue \u{2212}17 \u{b7} Dark \u{2212}15"
    );
    assert_eq!(zones_change_display("Blue +12"), "Blue +12");
    assert_eq!(zones_change_display("about the same"), "about the same");
}

#[test]
fn a_strip_without_both_sides_has_no_zones_row() {
    let broken = SessionMetrics::measure(&session(round_brilliant(), unsolvable()));
    assert_eq!(broken.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG).zones, None);
}

#[test]
fn a_frosted_side_is_measured_on_the_frosted_stone() {
    let session = session(round_brilliant(), frosted_brilliant());
    let (before, after) = pair(&session);
    assert!(
        before.finishes().is_empty(),
        "a polished side is the all-polished form"
    );
    assert!(
        after.finishes().contains(&FacetFinish::Frosted),
        "the frosted tiers reach the finish list"
    );
    let strip = SessionMetrics::measure(&session).strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert!(
        strip.rows.iter().any(|row| row.before != row.after),
        "frosting every facet must move at least one figure"
    );

    let twice = SessionMetrics::measure(&self::session(frosted_brilliant(), frosted_brilliant()))
        .strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    for row in &twice.rows {
        assert_eq!(
            row.before, row.after,
            "{}: the same frosted stone gives the same figures",
            row.label
        );
    }
}

/// The compare figures are scores, so they are measured under the grading tray
/// (`canonical_environment()`), not under the viewport's lighting preset.
#[test]
fn the_compare_figures_are_scored_under_the_grading_tray() {
    let session = session(round_brilliant(), round_brilliant());
    let (side, _) = pair(&session);
    let under_tray = measure_table_up_finished(
        FinishedStone::new(side.stone.as_geometry(), &side.finishes()),
        side.material.as_ref().expect("Diamond resolves"),
    );
    assert_eq!(figures_for(side).expect("a solving side"), under_tray);
}

/// The table-up rating of `design` in diamond, taken from a stone built here.
fn face_rating(design: &Design) -> pleochroma::color::metrics::GemOpticalMetrics {
    let solved = design.solve().expect("the fixture solves");
    let planes = crate::solve_policy::design_to_gpu_planes_from_solved(design, &solved);
    let finishes = design.facet_finishes_from_solved(&solved, &planes);
    pleochroma::color::metrics::evaluate_gem_optical_metrics_finished(
        FinishedStone::new(
            pleochroma::geometry::StoneGeometry::planes_only(&planes),
            &finishes,
        ),
        &pleochroma::optics::materials::GemMaterial::diamond(),
        0.0,
        std::f32::consts::FRAC_PI_2,
        pleochroma::color::metrics::canonical_environment(),
    )
}

/// Fails when a side is not the face-grid rating of its own design, or the change does
/// not turn its sign when the two designs swap places.
#[test]
fn both_sides_are_their_own_face_grid_ratings_and_swap_with_the_sign() {
    let (plain, frosted) = (
        face_rating(&round_brilliant()),
        face_rating(&frosted_brilliant()),
    );
    assert!(plain.measured && frosted.measured);
    let delta = frosted.brilliance_pct - plain.brilliance_pct;
    assert!(
        delta.abs() > 0.1,
        "premise: the designs rate apart, {delta}"
    );

    let forward = SessionMetrics::measure(&session(round_brilliant(), frosted_brilliant()));
    let back = SessionMetrics::measure(&session(frosted_brilliant(), round_brilliant()));
    for (figures, direct) in [
        (forward.before, &plain),
        (forward.after, &frosted),
        (back.before, &frosted),
        (back.after, &plain),
    ] {
        let figures = figures.expect("a solving side");
        assert_eq!(
            [
                figures.brilliance_pct,
                figures.windowing_pct,
                figures.extinction_pct,
                figures.fire_index,
                figures.scintillation_pct,
            ]
            .map(f32::to_bits),
            [
                direct.brilliance_pct,
                direct.windowing_pct,
                direct.extinction_pct,
                direct.fire_index,
                direct.scintillation_pct,
            ]
            .map(f32::to_bits)
        );
    }

    let brilliance = |metrics: &SessionMetrics| {
        metrics
            .strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG)
            .rows
            .into_iter()
            .find(|row| row.label == "Brilliance")
            .expect("the strip has a Brilliance row")
    };
    let (row, swapped) = (brilliance(&forward), brilliance(&back));
    assert_eq!(row.before, swapped.after);
    assert_eq!(row.after, swapped.before);
    let (plus, minus) = ('+', '\u{2212}');
    let (first, second) = if delta > 0.0 {
        (plus, minus)
    } else {
        (minus, plus)
    };
    assert!(row.change.starts_with(first), "{}", row.change);
    assert!(swapped.change.starts_with(second), "{}", swapped.change);
}

#[test]
fn a_polished_side_is_measured_exactly_as_before_frosting_was_scored() {
    let session = session(round_brilliant(), round_brilliant());
    let (side, _) = pair(&session);
    let direct = crate::metric_deltas::measure_table_up_geom(
        side.stone.as_geometry(),
        side.material.as_ref().expect("Diamond resolves"),
    );
    let measured = figures_for(side).expect("a solving side");
    assert_eq!(
        measured, direct,
        "no frosted facet: the geometry call, bit for bit"
    );
}

#[test]
fn the_frosted_girdle_of_a_side_design_reaches_its_finishes_and_the_tilt_request() {
    let session = session(round_brilliant(), frosted_girdle_brilliant());
    let (before, after) = pair(&session);
    assert_eq!(before.finishes(), [] as [FacetFinish; 0]);
    let girdle = after.finishes();
    assert!(
        girdle.contains(&FacetFinish::Frosted),
        "the girdle band is frosted"
    );
    assert!(
        girdle.contains(&FacetFinish::Polished),
        "and only the girdle band"
    );
    let mut metrics = SessionMetrics::measure(&session);
    let request = metrics.begin_tilt(&session).expect("both sides measured");
    assert_eq!(request.sides[0].finishes, [] as [FacetFinish; 0]);
    assert_eq!(
        request.sides[1].finishes, girdle,
        "the tilt run measures the same finishes as the table-up figures"
    );
}

#[test]
fn the_snapshot_sentence_sees_frosting() {
    let polished = round_brilliant();
    let frosted = frosted_brilliant();
    let solved_polished = polished.solve().expect("solves");
    let solved_frosted = frosted.solve().expect("solves");
    let same = snapshot_summary(
        &frosted,
        Some(&solved_frosted),
        &frosted,
        Some(&solved_frosted),
        &[],
    );
    assert_eq!(same, "No clear optical difference.");
    let moved = snapshot_summary(
        &polished,
        Some(&solved_polished),
        &frosted,
        Some(&solved_frosted),
        &[],
    );
    assert_ne!(
        moved, "No clear optical difference.",
        "frosting every facet is an optical change"
    );
    assert!(!moved.contains('\n'), "one line");
}

#[test]
fn a_side_that_does_not_solve_has_no_figures_and_the_note_names_it() {
    let after_broken = SessionMetrics::measure(&session(round_brilliant(), unsolvable()));
    let strip = after_broken.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert!(strip.rows.is_empty() && strip.summary.is_empty());
    assert_eq!(
        strip.note,
        "The after side does not solve into a closed stone, so there are no optical figures to compare."
    );
    assert!(!strip.tilt_available);

    let before_broken = SessionMetrics::measure(&session(unsolvable(), round_brilliant()));
    assert!(
        before_broken
            .strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG)
            .note
            .starts_with("The before side does not solve")
    );

    let both = SessionMetrics::measure(&session(unsolvable(), unsolvable()));
    assert!(
        both.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG)
            .note
            .starts_with("Neither side solves")
    );
}

#[test]
fn a_tilt_run_starts_once_and_is_tracked_by_its_run_number() {
    let session = session(round_brilliant(), steeper_crown());
    let mut metrics = SessionMetrics::measure(&session);
    let request = metrics
        .begin_tilt(&session)
        .expect("both sides are measured");
    assert_eq!(request.run, 1);
    assert!(metrics.begin_tilt(&session).is_none(), "one run at a time");
    let strip = metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert!(strip.tilt_running && !strip.tilt_available && !strip.tilt_done);

    assert!(metrics.tilt_progress(1, 721));
    assert!((metrics.progress_fraction() - 0.5).abs() < 1e-6);
    assert!(
        !metrics.tilt_progress(2, 800),
        "another run's report is stale"
    );

    assert!(metrics.tilt_finished(
        1,
        &TiltOutcome::Profiles {
            before: profiles(50.0),
            after: profiles(53.0),
        }
    ));
    let strip = metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert!(strip.tilt_done && !strip.tilt_running && !strip.tilt_available);
    assert_eq!(strip.rows.len(), 9);
    assert_eq!(strip.rows[6].label, "Tilt Brilliance");
    assert!(
        strip.summary.lines().last().is_some_and(|line| line
            .starts_with("Averaged over all tilts, the after design returns more light (+3 %)")),
        "{}",
        strip.summary
    );
    assert!(
        metrics.begin_tilt(&session).is_none(),
        "the averages are in: nothing to ask for"
    );
    assert!(
        !metrics.tilt_finished(1, &TiltOutcome::Stopped),
        "the run is over"
    );
}

#[test]
fn the_default_range_gives_the_plus_minus_ninety_mean_bit_for_bit() {
    let before = profiles(50.0);
    let after = profiles(53.0);
    let full_before = average_axis_profiles(&before).expect("measured");
    let full_after = average_axis_profiles(&after).expect("measured");
    let metrics = finished_with(before, after);
    let strip = metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    let expected = metric_rows(
        &metrics.before.expect("measured"),
        &metrics.after.expect("measured"),
        Some((&full_before, &full_after)),
    );
    assert_eq!(
        strip.rows, expected,
        "every tilt row is the plus-minus 90 mean"
    );
    assert!(
        strip
            .summary
            .lines()
            .last()
            .is_some_and(|line| line.starts_with("Averaged over all tilts, ")),
        "{}",
        strip.summary
    );
}

#[test]
fn a_new_range_averages_the_kept_profiles_again_and_back_to_ninety_is_bit_equal() {
    let metrics = finished_with(profiles(50.0), profiles(53.0));
    let first = metrics.strip(90);
    let narrow = metrics.strip(30);
    assert_ne!(
        first.rows, narrow.rows,
        "a window of 30 degrees reads other means"
    );
    assert!(narrow.tilt_done && !narrow.tilt_running);
    assert!(
        narrow
            .summary
            .lines()
            .last()
            .is_some_and(|line| line.starts_with("Averaged over tilts up to 30°, ")),
        "{}",
        narrow.summary
    );
    let again = metrics.strip(90);
    assert_eq!(first, again, "back at 90 the first rows return bit for bit");
    let hand = average_axis_profiles_within(&profiles(50.0), 30.0).expect("measured");
    assert_eq!(
        narrow.rows[6].before,
        format!("{:.1} %", hand.brilliance_pct),
        "the 30 degree row is the mean of the kept profiles"
    );
}

#[test]
fn cancelling_stops_the_thread_and_makes_late_reports_stale() {
    let session = session(round_brilliant(), steeper_crown());
    let mut metrics = SessionMetrics::measure(&session);
    let request = metrics.begin_tilt(&session).expect("started");
    assert!(!request.cancel.load(Ordering::Relaxed));
    assert!(metrics.cancel_tilt());
    assert!(
        request.cancel.load(Ordering::Relaxed),
        "cancel flag is raised"
    );
    assert!(!metrics.cancel_tilt(), "nothing left to cancel");
    assert!(!metrics.tilt_progress(1, 10));
    assert!(!metrics.tilt_finished(1, &TiltOutcome::Stopped));
    let strip = metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert!(strip.tilt_available && !strip.tilt_running);
    assert_eq!(strip.note, "", "a cancel is not a failure");
    // A new run can be started and gets a new number.
    let second = metrics.begin_tilt(&session).expect("again");
    assert_eq!(second.run, 2);
}

#[test]
fn dropping_the_session_metrics_stops_a_running_tilt() {
    let session = session(round_brilliant(), steeper_crown());
    let mut metrics = SessionMetrics::measure(&session);
    let request = metrics.begin_tilt(&session).expect("started");
    drop(metrics);
    assert!(request.cancel.load(Ordering::Relaxed));
}

#[test]
fn a_stop_nobody_asked_for_shows_as_a_failure_and_can_be_retried() {
    let session = session(round_brilliant(), steeper_crown());
    let mut metrics = SessionMetrics::measure(&session);
    let _request = metrics.begin_tilt(&session).expect("started");
    assert!(metrics.tilt_finished(1, &TiltOutcome::Stopped));
    let strip = metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert!(
        strip
            .note
            .starts_with("The tilt average stopped after an internal error")
    );
    assert!(strip.tilt_available, "Failed allows another try");
    assert_eq!(strip.rows.len(), 6);
    assert!(metrics.begin_tilt(&session).is_some());
}

#[test]
fn a_thread_that_would_not_start_is_reported_and_retryable() {
    let session = session(round_brilliant(), steeper_crown());
    let mut metrics = SessionMetrics::measure(&session);
    let _request = metrics.begin_tilt(&session).expect("started");
    assert!(
        metrics.tilt_failed_to_start(1, "The tilt average could not start: no thread.".to_owned())
    );
    assert_eq!(
        metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG).note,
        "The tilt average could not start: no thread."
    );
    assert!(
        !metrics.tilt_failed_to_start(1, "again".to_owned()),
        "no longer running"
    );
}

/// A refused pose worker thread ends the run with its own sentence on the strip, not the
/// "internal error" text.
#[test]
fn a_refused_pose_worker_shows_its_own_sentence_on_the_strip() {
    let session = session(round_brilliant(), steeper_crown());
    let mut metrics = SessionMetrics::measure(&session);
    let _request = metrics.begin_tilt(&session).expect("started");
    let sentence = "The tilt average could not run: no worker. Press Tilt Average to try again.";
    assert!(metrics.tilt_finished(1, &TiltOutcome::Failed(sentence.to_owned())));
    assert_eq!(
        metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG).note,
        sentence
    );
}

#[test]
fn a_measured_session_is_unrated_until_the_host_starts_the_rating() {
    let session = session(round_brilliant(), steeper_crown());
    let metrics = SessionMetrics::measure(&session);
    let strip = metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert_eq!(strip.pattern_state, PATTERN_UNRATED);
    assert_eq!(strip.pattern_row_count, 0);
    assert_eq!(strip.rows.len(), 6, "no pattern rows before the rating");
    assert_eq!(strip.pattern_missing, "Pattern: not rated yet");
    assert_eq!(strip.pattern_sentence, "");
}

#[test]
fn a_shown_session_begins_the_rating_and_the_tilt_run_at_once() {
    let session = session(round_brilliant(), steeper_crown());
    let mut metrics = SessionMetrics::measure(&session);
    let pattern = metrics
        .begin_pattern(&session)
        .expect("the rating starts");
    let tilt = metrics.begin_tilt(&session).expect("the tilt run starts");
    assert_ne!(pattern.run, tilt.run, "each run has its own number");
    let strip = metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert_eq!(strip.pattern_state, PATTERN_RATING);
    assert_eq!(strip.pattern_missing, "Pattern: measuring");
    assert!(strip.tilt_running && !strip.tilt_available && !strip.tilt_done);
    assert!(strip.note.is_empty(), "nothing failed: {:?}", strip.note);
}

#[test]
fn a_side_that_does_not_solve_cannot_be_rated() {
    let session = session(round_brilliant(), unsolvable());
    let mut metrics = SessionMetrics::measure(&session);
    assert!(metrics.begin_pattern(&session).is_none());
    assert_eq!(
        metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG).pattern_state,
        PATTERN_NONE
    );
}

#[test]
fn a_running_rating_blocks_a_second_one_and_a_stale_report_changes_nothing() {
    let session = session(round_brilliant(), steeper_crown());
    let mut metrics = SessionMetrics::measure(&session);
    let request = metrics.begin_pattern(&session).expect("started");
    assert_eq!(
        metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG).pattern_state,
        PATTERN_RATING
    );
    assert_eq!(
        metrics
            .strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG)
            .pattern_missing,
        "Pattern: measuring"
    );
    assert!(metrics.begin_pattern(&session).is_none());
    assert!(!metrics.pattern_finished(request.run + 1, PatternOutcome::Stopped));
    assert!(metrics.pattern_finished(request.run, PatternOutcome::Stopped));
    let strip = metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert_eq!(strip.pattern_state, PATTERN_UNRATED);
    assert!(strip.note.contains("pattern rating stopped"));
    assert!(
        metrics.begin_pattern(&session).is_some(),
        "asked again"
    );
}

mod rows;
mod sides;

/// A stack in which one cell is static only and another is the viewer's reflection only.
fn mixed_stack() -> PatternStack {
    let cell = |state: CellState| PatternCell {
        state,
        zone: [0.0; 3],
        exit: None,
        path: None,
    };
    // A 4x4 stack: corners off the stone, the middle four cells center, the rest rim.
    let mut region = vec![REGION_RIM; 16];
    for index in [0, 3, 12, 15] {
        region[index] = REGION_OFF_STONE;
    }
    for index in [5, 6, 9, 10] {
        region[index] = REGION_CENTER;
    }
    // Pose 0: cell 5 is the viewer's reflection, cell 6 is lit. Pose 1: cell 5 is lit, so
    // cell 5 is not static; cell 6 is lit again, so cell 6 is static.
    let mut first = vec![cell(CellState::Unlit); 16];
    first[5] = cell(CellState::Observer);
    first[6] = cell(CellState::Lit);
    let mut second = first.clone();
    second[5] = cell(CellState::Lit);
    PatternStack {
        grid: 4,
        region,
        poses: vec![PatternPose { cells: first }, PatternPose { cells: second }],
    }
}

/// The two maps are drawn as `pattern_maps` returns them: "Static When Rocked" first, then
/// "Viewer's Reflection", both `MAP_SIZE` pixels square as straight-alpha RGBA8.
#[test]
fn the_pattern_maps_mark_static_cells_first_and_observer_cells_second() {
    let (static_map, reflection_map) = pattern_maps(&mixed_stack(), false);
    let bytes = (MAP_SIZE * MAP_SIZE * 4) as usize;
    assert_eq!(static_map.len(), bytes);
    assert_eq!(reflection_map.len(), bytes);
    let alpha = |map: &[u8], x: u32, y: u32| {
        let at = ((y * MAP_SIZE + x) * 4 + 3) as usize;
        map[at]
    };
    // Cell 5 (row 1, column 1) is the viewer's reflection only: marked in the second map.
    assert!(alpha(&static_map, 96, 96) < alpha(&reflection_map, 96, 96));
    // Cell 6 (row 1, column 2) is static only: marked in the first map.
    assert!(alpha(&static_map, 160, 96) > alpha(&reflection_map, 160, 96));
    // Off the stone (cell 0, the top-left corner) both maps are transparent.
    assert_eq!(alpha(&static_map, 32, 32), 0);
    assert_eq!(alpha(&reflection_map, 32, 32), 0);
}
