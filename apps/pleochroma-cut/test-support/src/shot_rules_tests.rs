//! Unit tests of [`crate::shot_rules`].

use std::time::Duration;

use pleochroma_editor::compare_view::strip::{PATTERN_NONE, PATTERN_RATED, PATTERN_RATING};

use crate::screen_rect::Rect;
use crate::shot_rules::{
    AcceptedTrace, Comparison, LiveRender, LiveTrace, LiveTraceWatch, PictureNeeds,
    best_candidate_shown, card_shown, default_quality_shown,
    drawn_at_size, first_layer, gallery_shown, hint_shown, holds_row, job_view_shown,
    layer_drawn, layout_pictures, listed, load_by_hand, optimize_tab_shown, pattern_drawn,
    pictures_differ, picture_needs, section_crop, side_nudges, solved, tilt_rows_shown,
    trials_measured, variant_ready,
};

const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

#[test]
fn a_design_is_solved_when_it_stands_still_and_says_so() {
    assert_eq!(
        [
            solved(false, "solved"),
            solved(true, "solved"),
            solved(false, "failed"),
            solved(false, ""),
        ],
        [true, false, false, false]
    );
}

#[test]
fn the_first_weakness_with_a_layer_is_taken() {
    let none = Err("the look found no weakness with a layer".to_owned());
    assert_eq!(first_layer(&[0, 2, 1]), Ok(2));
    assert_eq!(first_layer(&[1]), Ok(1));
    assert_eq!(first_layer(&[0, 0]), none);
    assert_eq!(first_layer(&[]), none);
}

#[test]
fn a_layer_counts_only_when_it_is_drawn() {
    let cases = [
        ((true, true, 800, ""), Ok(true)),
        ((true, true, 0, ""), Ok(false)),
        ((true, false, 800, ""), Ok(false)),
        ((false, true, 800, ""), Ok(false)),
        (
            (true, true, 800, "The look failed."),
            Err("the layers are not drawn: The look failed.".to_owned()),
        ),
    ];
    for ((sensed, ready, width, note), expected) in cases {
        assert_eq!(
            layer_drawn(sensed, ready, width, note),
            expected,
            "{sensed} {ready} {width} {note}"
        );
    }
}

#[test]
fn a_side_is_changed_by_one_tangent_ratio() {
    let tiers = [
        ("G1", 90.0),
        ("P1", 41.0),
        ("P2", 45.0),
        ("C1", 45.0),
        ("C2", 35.0),
        ("C3", 15.0),
        ("C0", 0.0),
        ("T", 0.0),
    ]
    .map(|(name, angle)| (name.to_owned(), angle));
    for (side, factor, expected) in [
        (
            'C',
            0.85,
            &[(3, -4.6355_f32), (4, -4.2399), (5, -2.1694)][..],
        ),
        ('P', 1.1, &[(1, 2.7178), (2, 2.7263)][..]),
    ] {
        let found = side_nudges(&tiers, side, factor).expect("tiers to change");
        assert_eq!(found.len(), expected.len(), "{side}: {found:?}");
        for (&(position, degrees), &(wanted, change)) in found.iter().zip(expected) {
            assert_eq!(position, wanted, "{side}: {found:?}");
            assert!((degrees - change).abs() < 0.001, "{side}: {found:?}");
        }
    }
    let none = |side: char| {
        Err(format!(
            "the design has no {side} tier with an angle to change"
        ))
    };
    assert_eq!(side_nudges(&tiers, 'X', 0.85), none('X'));
    let flat = [("G1", 90.0), ("C0", 0.0)].map(|(name, angle)| (name.to_owned(), angle));
    assert_eq!(side_nudges(&flat, 'C', 0.85), none('C'));
}

#[test]
fn a_variant_is_there_when_its_row_has_a_picture() {
    let rows = |list: &[(&str, bool)]| -> Vec<(String, bool)> {
        list.iter()
            .map(|&(name, has)| (name.to_owned(), has))
            .collect()
    };
    let name = "Shorter Crown";
    let cases = [
        (rows(&[("Mine", true), (name, false)]), false),
        (rows(&[("Mine", true), (name, true)]), true),
        (rows(&[("Mine", true)]), false),
        (rows(&[]), false),
    ];
    for (list, expected) in cases {
        assert_eq!(variant_ready(&list, name), expected, "{list:?}");
    }
}

#[test]
fn two_equal_thumbnails_are_refused() {
    let same: &[u8] = &[1, 2, 3, 4];
    let other: &[u8] = &[1, 2, 3, 5];
    let one: &[u8] = &[1];
    let empty: &[u8] = &[];
    let none = Err("a variant has no picture".to_owned());
    assert_eq!(pictures_differ(Some(same), Some(other)), Ok(()));
    assert_eq!(
        pictures_differ(Some(same), Some(same)),
        Err("the two variants look the same".to_owned())
    );
    assert_eq!(pictures_differ(None, Some(one)), none);
    assert_eq!(pictures_differ(Some(one), Some(empty)), none);
}

#[test]
fn a_missing_picture_of_a_layout_is_told() {
    assert_eq!(layout_pictures(&[]), Ok(()));
    assert_eq!(layout_pictures(&[true, true]), Ok(()));
    assert_eq!(
        layout_pictures(&[true, false]),
        Err("1 picture of the layouts is missing".to_owned())
    );
    assert_eq!(
        layout_pictures(&[true, false, false]),
        Err("2 pictures of the layouts are missing".to_owned())
    );
}

#[test]
fn the_picked_candidate_is_whole_in_the_picture() {
    let crop = rect(1400.0, 100.0, 500.0, 900.0);
    let inside = Some(rect(1410.0, 400.0, 480.0, 60.0));
    let low = Some(rect(1410.0, 970.0, 480.0, 60.0));
    let cases = [
        (0, inside, Ok(())),
        (0, low, Err("candidate 1 is cut off")),
        (0, None, Err("the list of candidates is not on screen")),
        (1, inside, Err("candidate 1 is picked, not the best one")),
        (-1, None, Err("candidate -1 is picked, not the best one")),
    ];
    for (selected, row, expected) in cases {
        assert_eq!(
            best_candidate_shown(selected, row, crop),
            expected.map_err(str::to_owned),
            "{selected} {row:?}"
        );
    }
}

#[test]
fn the_comparison_is_shown_with_its_tilt_rows() {
    let areas = [rect(0.0, 0.0, 600.0, 400.0), rect(300.0, 50.0, 280.0, 340.0)];
    let place = rect(300.0, 300.0, 280.0, 18.0);
    let row = |y: f32| rect(300.0, y, 280.0, 18.0);
    let rows = [row(318.0), row(336.0), row(354.0)];
    let cut_fourth = [rows[0], rows[1], rows[2], rect(300.0, 372.0, 280.0, 40.0)];
    let low_third = [rows[0], rows[1], row(380.0)];
    let high = rect(300.0, 20.0, 280.0, 18.0);
    let ninety = "Tilt average to \u{b1}90\u{b0}";
    let shown = |range: &str, caption: Option<(&str, Rect)>, rows: &[Rect]| {
        tilt_rows_shown(range, caption, rows, areas)
    };
    let cut = Err("the comparison does not show its tilt rows".to_owned());
    let range = "to \u{b1}90\u{b0}";
    assert_eq!(shown(range, Some((ninety, place)), &rows), Ok(()));
    assert_eq!(shown(range, Some((ninety, place)), &cut_fourth), Ok(()));
    assert_eq!(
        shown(range, None, &[]),
        Err("the comparison shows no tilt average".to_owned())
    );
    assert_eq!(
        shown("to \u{b1}30\u{b0}", Some((ninety, place)), &rows),
        Err(
            "the caption reads \"Tilt average to \u{b1}90\u{b0}\", not \"Tilt average to \
             \u{b1}30\u{b0}\""
                .to_owned()
        )
    );
    assert_eq!(shown(range, Some((ninety, place)), &rows[..2]), cut);
    assert_eq!(shown(range, Some((ninety, place)), &low_third), cut);
    assert_eq!(shown(range, Some((ninety, high)), &rows), cut);
}

#[test]
fn the_figures_card_is_shown_open_with_its_tilt_averages() {
    let view = rect(0.0, 0.0, 640.0, 700.0);
    let card = rect(10.0, 60.0, 260.0, 400.0);
    let place = rect(20.0, 380.0, 200.0, 15.0);
    let range = "to \u{b1}90\u{b0}";
    let ninety = "Tilt average to \u{b1}90\u{b0}";
    let unfit = Err("the figures card does not fit into the picture".to_owned());
    assert_eq!(card_shown(range, Some((ninety, place)), card, view), Ok(()));
    assert_eq!(
        card_shown(range, None, card, view),
        Err("the figures card is folded".to_owned())
    );
    assert_eq!(
        card_shown("to \u{b1}30\u{b0}", Some((ninety, place)), card, view),
        Err(
            "the caption reads \"Tilt average to \u{b1}90\u{b0}\", not \"Tilt average to \
             \u{b1}30\u{b0}\""
                .to_owned()
        )
    );
    let tall = rect(10.0, 60.0, 260.0, 700.0);
    assert_eq!(card_shown(range, Some((ninety, place)), tall, view), unfit);
    let low = rect(20.0, 470.0, 200.0, 15.0);
    assert_eq!(card_shown(range, Some((ninety, low)), card, view), unfit);
}

#[test]
fn the_section_is_cut_from_its_heading_to_the_next_one() {
    let area = rect(500.0, 100.0, 900.0, 800.0);
    let card = rect(480.0, 40.0, 940.0, 1000.0);
    let line = |y: f32| rect(520.0, y, 200.0, 22.0);
    let cases = [
        (120.0, Some(600.0), rect(480.0, 108.0, 940.0, 484.0)),
        (108.0, Some(600.0), rect(480.0, 100.0, 940.0, 492.0)),
        (120.0, None, rect(480.0, 108.0, 940.0, 792.0)),
        (120.0, Some(950.0), rect(480.0, 108.0, 940.0, 792.0)),
    ];
    for (heading, next, expected) in cases {
        assert_eq!(
            section_crop(area, card, line(heading), next.map(line)),
            expected,
            "{heading} {next:?}"
        );
    }
}

#[test]
fn a_row_outside_the_crop_is_refused() {
    let crop = rect(480.0, 108.0, 940.0, 484.0);
    let row = |y: f32| Some(rect(500.0, y, 900.0, 28.0));
    let refused = Err("the saved copy is not in the picture".to_owned());
    assert_eq!(holds_row("the saved copy", crop, row(500.0)), Ok(()));
    assert_eq!(holds_row("the saved copy", crop, row(580.0)), refused);
    assert_eq!(holds_row("the saved copy", crop, None), refused);
}

const fn live(has_picture: bool, current: bool, running: bool, done: i32, target: i32) -> LiveRender {
    LiveRender {
        has_picture,
        current,
        running,
        done,
        target,
    }
}

#[test]
fn a_live_render_is_finished_only_with_all_its_samples() {
    let cases = [
        (live(true, true, false, 1024, 1024), true),
        (live(true, true, true, 59, 1024), false),
        (live(true, true, false, 1023, 1024), false),
        (live(true, true, false, 0, 0), false),
        (live(false, true, false, 1024, 1024), false),
        (live(true, false, false, 1024, 1024), false),
        (live(true, true, true, 1024, 1024), false),
    ];
    for (render, expected) in cases {
        assert_eq!(render.finished(), expected, "{render:?}");
    }
    let unfinished = live(true, true, true, 59, 1024);
    assert_eq!(unfinished.mark("Tracing", &[0.42]), "59 of 1024, Tracing, 0.42");
    assert_eq!(unfinished.mark("", &[]), "59 of 1024, ");
}

const HOLD: Duration = Duration::from_secs(2);
const STALL: Duration = Duration::from_secs(300);
const HOUR: Duration = Duration::from_secs(3600);
const TWO_HOURS: Duration = Duration::from_secs(7200);

fn local_trace(frame: usize, samples: u32, converged: bool) -> LiveTrace {
    LiveTrace {
        display: live(true, true, !converged, i32::try_from(samples).unwrap(), 1024),
        scene: Some(19),
        displayed_frame: frame,
        local: true,
        accepted: Some(AcceptedTrace { scene: 19, frame, samples, target: 1024, converged }),
    }
}

#[test]
fn only_joint_accepted_progress_crosses_the_old_live_trace_limit() {
    let old_limit = Err("not finished after 3600 s without verified sample progress");
    let start = local_trace(1, 200, false);
    let unchanged = local_trace(2, 200, false);
    let mut watch = LiveTraceWatch::new(HOLD, TWO_HOURS);
    assert_eq!(watch.look(Duration::ZERO, start), Ok(false));
    assert_eq!(watch.look(Duration::from_secs(3599), unchanged), Ok(false));
    assert_eq!(watch.look(HOUR, local_trace(3, 201, false)), old_limit);

    let mut watch = LiveTraceWatch::new(HOLD, STALL);
    for index in 0..=30_u32 {
        let now = Duration::from_secs(120 * u64::from(index));
        let frame = usize::try_from(index).unwrap() + 1;
        assert_eq!(watch.look(now, local_trace(frame, index + 10, false)), Ok(false));
    }
    let final_frame = local_trace(32, 1024, true);
    assert_eq!(watch.look(HOUR + Duration::from_secs(1), final_frame), Ok(false));
    assert_eq!(watch.look(HOUR + Duration::from_secs(3), final_frame), Ok(true));
}

#[test]
fn progressing_local_trace_stops_at_two_hours_and_stalls_between_reports() {
    let mut watch = LiveTraceWatch::new(HOLD, STALL);
    for index in 0..60_u32 {
        let now = Duration::from_secs(120 * u64::from(index));
        let frame = usize::try_from(index).unwrap() + 1;
        assert_eq!(watch.look(now, local_trace(frame, index + 10, false)), Ok(false));
    }
    let final_frame = local_trace(61, 1024, true);
    assert_eq!(watch.look(Duration::from_secs(7199), final_frame), Ok(false));
    assert_eq!(watch.look(TWO_HOURS, final_frame), Err("not finished after the 7200 s hard limit"));

    let mut watch = LiveTraceWatch::new(HOLD, STALL);
    let start = Duration::from_secs(1);
    assert_eq!(watch.look(Duration::ZERO, local_trace(1, 10, false)), Ok(false));
    assert_eq!(watch.look(start, local_trace(2, 11, false)), Ok(false));
    let same_samples = local_trace(500, 11, false);
    assert_eq!(watch.look(STALL, same_samples), Ok(false));
    assert_eq!(
        watch.look(start + STALL, local_trace(501, 12, false)),
        Err("no verified sample progress within the configured stall timeout"),
    );
}

#[test]
fn a_local_live_wait_rejects_movement_stale_frames_and_regressions() {
    let next = local_trace(10, 64, false);
    let receipt = next.accepted.unwrap();
    let loss = "the local trace lost its accepted final-quality picture";
    let regression = "the accepted local trace regressed or its receipt changed";
    let cases = [
        (LiveTrace { accepted: None, ..next }, loss),
        (LiveTrace { displayed_frame: 11, ..next }, loss),
        (LiveTrace { accepted: Some(AcceptedTrace { scene: 18, ..receipt }), ..next }, loss),
        (LiveTrace { display: LiveRender { done: 65, ..next.display }, ..next }, loss),
        (LiveTrace { scene: Some(20), ..next }, "the scene changed while the local trace was settling"),
        (LiveTrace { display: LiveRender { target: 512, ..next.display }, ..next },
            "the sample target changed while the local trace was settling"),
        (LiveTrace { local: false, ..next }, "the effective compute target changed during a local trace"),
        (local_trace(8, 63, false), regression),
        (local_trace(10, 62, false), regression),
        (local_trace(9, 64, false), regression),
    ];
    for (changed, error) in cases {
        let mut watch = LiveTraceWatch::new(HOLD, STALL);
        assert_eq!(watch.look(Duration::ZERO, local_trace(9, 63, false)), Ok(false));
        assert_eq!(watch.look(Duration::from_secs(1), changed), Err(error), "{changed:?}");
    }
}

#[test]
fn local_screenshot_requires_a_current_converged_receipt_that_stays_on_screen() {
    let frame = local_trace(90, 1024, true);
    let receipt = frame.accepted.unwrap();
    let complete_but_running = local_trace(90, 1024, false);
    let cases = [
        local_trace(89, 0, false),
        local_trace(89, 1023, true),
        complete_but_running,
        LiveTrace { display: LiveRender { running: false, ..complete_but_running.display },
            ..complete_but_running },
        LiveTrace { display: LiveRender { current: false, ..frame.display }, ..frame },
        LiveTrace { display: LiveRender { has_picture: false, ..frame.display }, ..frame },
        LiveTrace { display: LiveRender { target: 0, ..frame.display }, ..frame },
        LiveTrace { accepted: Some(AcceptedTrace { scene: 18, ..receipt }), ..frame },
        LiveTrace { accepted: None, ..frame },
    ];
    for incomplete in cases {
        let mut watch = LiveTraceWatch::new(HOLD, STALL);
        assert_eq!(watch.look(Duration::ZERO, incomplete), Ok(false));
        assert_eq!(watch.look(HOLD, incomplete), Ok(false), "{incomplete:?}");
    }
    let mut watch = LiveTraceWatch::new(HOLD, STALL);
    assert_eq!(watch.look(Duration::ZERO, frame), Ok(false));
    let replacement = local_trace(91, 1024, true);
    assert_eq!(watch.look(HOLD, replacement), Ok(false));
    assert_eq!(watch.look(HOLD + HOLD, replacement), Ok(true));

    let mut next_wait = LiveTraceWatch::new(HOLD, Duration::from_secs(1));
    let other_scene = LiveTrace {
        scene: Some(20),
        accepted: Some(AcceptedTrace { scene: 20, ..receipt }),
        ..frame
    };
    assert_eq!(next_wait.look(Duration::ZERO, other_scene), Ok(false));
    assert_eq!(next_wait.look(HOLD, other_scene), Ok(true));
}

#[test]
fn an_empty_list_and_a_traced_chip_are_refused() {
    let what = "the designs that work in Diamond";
    assert_eq!(
        listed(what, 0),
        Err("the designs that work in Diamond: the list is empty".to_owned())
    );
    assert_eq!(listed(what, 1), Ok(()));
    assert_eq!(hint_shown(1), Ok(()));
    assert_eq!(
        hint_shown(0),
        Err("the RI chip is in state 0, not on the hint".to_owned())
    );
    assert_eq!(
        hint_shown(2),
        Err("the RI chip is in state 2, not on the hint".to_owned())
    );
}

#[test]
fn every_view_waits_for_the_picture_it_draws() {
    const fn needs(solid: bool, sized: bool, traced: bool) -> PictureNeeds {
        PictureNeeds {
            solid,
            sized,
            traced,
        }
    }
    let cases = [
        ((false, true, 0), needs(true, true, false)),
        ((false, true, 1), needs(false, false, true)),
        ((false, true, 4), needs(false, false, true)),
        ((false, true, 2), needs(true, true, true)),
        ((false, true, 5), needs(true, true, true)),
        ((false, true, 3), needs(true, false, false)),
        ((false, true, 6), needs(false, false, false)),
        ((false, true, -1), needs(false, false, false)),
        ((false, false, 0), needs(false, false, false)),
        ((false, false, 1), needs(false, false, false)),
        ((true, false, 0), needs(true, true, false)),
        ((true, true, 1), needs(true, true, false)),
        ((true, false, 3), needs(true, true, false)),
    ];
    for ((cutting, shown, mode), expected) in cases {
        assert_eq!(
            picture_needs(cutting, shown, mode),
            expected,
            "cutting {cutting}, shown {shown}, mode {mode}"
        );
    }
}

#[test]
fn a_picture_of_another_size_does_not_fill_its_view() {
    let cases = [
        ([1748, 1281], true),
        ([1747, 1282], true),
        ([1746, 1281], false),
        ([1748, 1283], false),
        ([0, 0], false),
    ];
    for (drawn, expected) in cases {
        assert_eq!(
            drawn_at_size([874.0, 640.5], 2.0, drawn),
            expected,
            "{drawn:?}"
        );
    }
}

#[test]
fn the_pattern_pictures_are_drawn_when_both_views_have_one() {
    let cases = [
        (0, [1200, 300], true),
        (1, [1200, 300], false),
        (2, [1200, 300], false),
        (0, [0, 300], false),
        (0, [1200, 0], false),
    ];
    for (state, widths, expected) in cases {
        assert_eq!(pattern_drawn(state, widths), expected, "{state} {widths:?}");
    }
}

#[test]
fn trials_are_measured_only_when_the_expected_rows_have_all_three_optical_values() {
    let row = |ready: bool, cells: &[&str]| (ready, cells.iter().map(|text| (*text).to_owned()).collect());
    let first = row(true, &["57.0", "0.0", "31.0"]);
    let second = row(true, &["100.0", "0.0", "0.0"]);
    let both = [first.clone(), second];
    assert_eq!(trials_measured(1, &both[..1]), (true, "1 measured, 1 shown, 1 expected".to_owned()));
    assert_eq!(trials_measured(2, &both[..1]), (false, "1 measured, 1 shown, 2 expected".to_owned()));
    assert_eq!(trials_measured(2, &both), (true, "2 measured, 2 shown, 2 expected".to_owned()));
    assert!(!trials_measured(1, &both).0);
    assert!(!trials_measured(1, &[]).0);
    assert!(!trials_measured(0, &[]).0);
    for other in [
        row(false, &["57.0", "0.0", "31.0"]),
        row(false, &["\u{2014}", "\u{2014}", "\u{2014}"]),
        row(true, &[]),
        row(true, &["62.1", "12.0"]),
        row(true, &["62.1", "\u{2014}", "25.9"]),
        row(true, &["62.1", "  ", "25.9"]),
        row(true, &["62.1", "Unavailable", "25.9"]),
        row(true, &["62.1", "NaN", "25.9"]),
        row(true, &["62.1", "-0.1", "25.9"]),
        row(true, &["100.1", "12.0", "25.9"]),
    ] {
        assert_eq!(
            trials_measured(2, &[first.clone(), other]),
            (false, "1 measured, 2 shown, 2 expected".to_owned())
        );
    }
}

#[test]
fn a_comparison_is_finished_when_nothing_is_measured_any_more() {
    let case = |unsettled: Option<&str>,
                tilt_running: bool,
                tilt_done: bool,
                tilt_progress: f32,
                pattern_state: i32| Comparison {
        unsettled: unsettled.map(str::to_owned),
        tilt_running,
        tilt_done,
        tilt_progress,
        pattern_state,
    };
    let older = Some("the pictures are of an older view");
    let cases = [
        case(None, false, true, 1.0, PATTERN_RATED),
        case(None, true, false, 0.67, PATTERN_RATING),
        case(None, true, false, 0.67, PATTERN_RATED),
        case(None, false, true, 1.0, PATTERN_RATING),
        case(older, false, true, 1.0, PATTERN_RATED),
        case(None, false, false, 0.0, PATTERN_RATED),
        case(None, false, true, 1.0, PATTERN_NONE),
    ];
    let finished: Vec<bool> = cases.iter().map(Comparison::finished).collect();
    assert_eq!(finished, [true, false, false, false, false, true, true]);
    assert_eq!(cases[1].mark(), "settled, tilt 67 %, pattern 2");
    assert_eq!(
        cases[4].mark(),
        "the pictures are of an older view, tilt 100 %, pattern 3"
    );
    let refused = Err("the comparison was not measured: The pair has no girdle.".to_owned());
    let note = "The pair has no girdle.";
    assert_eq!(cases[0].measured(note), Ok(()));
    assert_eq!(cases[5].measured(note), refused);
    assert_eq!(cases[6].measured(note), refused);
}

#[test]
fn the_optimize_tab_is_shown_as_it_opens() {
    let dock = rect(1400.0, 100.0, 500.0, 900.0);
    let tiles = Some(rect(1410.0, 300.0, 480.0, 150.0));
    let high = Some(rect(1410.0, 60.0, 480.0, 150.0));
    let button = Some(rect(1410.0, 700.0, 480.0, 34.0));
    let low = Some(rect(1410.0, 980.0, 480.0, 34.0));
    let aim = "the shot changed the aim from 0 to 1";
    let no_tiles = "the tiles under AIM FOR are not whole in the picture";
    let no_button = "the Optimize button is not in the picture";
    let cases = [
        ([0, 0], tiles, button, Ok(())),
        ([0, 1], tiles, button, Err(aim)),
        ([0, 0], None, button, Err(no_tiles)),
        ([0, 0], high, button, Err(no_tiles)),
        ([0, 0], tiles, None, Err(no_button)),
        ([0, 0], tiles, low, Err(no_button)),
        ([0, 1], None, None, Err(aim)),
    ];
    for (aims, tiles, button, expected) in cases {
        assert_eq!(
            optimize_tab_shown(aims, tiles, button, dock),
            expected.map_err(str::to_owned),
            "{aims:?} {tiles:?} {button:?}"
        );
    }
}

#[test]
fn the_render_tab_is_shown_with_the_defaults_of_a_new_user() {
    let refused = |preset: i32, samples: i32| {
        Err(format!(
            "the Render tab does not show the default quality (tile {preset}, {samples} samples)"
        ))
    };
    assert_eq!(default_quality_shown(1, 256, [1, 1]), Ok(()));
    assert_eq!(default_quality_shown(3, 1024, [1, 3]), refused(3, 1024));
    assert_eq!(default_quality_shown(1, 1024, [1, 1]), refused(1, 1024));
    assert_eq!(default_quality_shown(3, 256, [1, 1]), refused(3, 256));
    assert_eq!(default_quality_shown(1, 256, [1, 3]), refused(1, 256));
}

#[test]
fn a_gallery_without_cards_or_columns_is_refused() {
    let none = Err("the Paths window lists no path".to_owned());
    let unlaid = Err("the Paths window has not laid out its cards".to_owned());
    assert_eq!(gallery_shown(3, 2), Ok(()));
    assert_eq!(gallery_shown(1, 1), Ok(()));
    assert_eq!(gallery_shown(0, 2), none);
    assert_eq!(gallery_shown(3, 0), unlaid);
    assert_eq!(gallery_shown(0, 0), none);
}

#[test]
fn a_job_view_is_the_picture_of_the_job_under_its_banner() {
    let cases = [
        (3, true, Ok(())),
        (1, true, Err("the picture belongs to owner 1, not to the job")),
        (3, false, Err("the job's banner is not on screen")),
        (0, false, Err("the picture belongs to owner 0, not to the job")),
    ];
    for (view_owner, banner, expected) in cases {
        assert_eq!(
            job_view_shown(view_owner, banner),
            expected.map_err(str::to_owned),
            "{view_owner} {banner}"
        );
    }
}

#[test]
fn the_design_is_loaded_by_hand_once_and_only_after_ten_seconds() {
    let cases = [
        (false, false, Duration::from_secs(10), false),
        (false, false, Duration::from_millis(10_001), true),
        (true, false, Duration::from_secs(11), false),
        (false, true, Duration::from_secs(11), false),
    ];
    for (asked, has_design, waited, expected) in cases {
        assert_eq!(
            load_by_hand(asked, has_design, waited),
            expected,
            "{asked} {has_design} {waited:?}"
        );
    }
}
