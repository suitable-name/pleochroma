//! Tests of the camera moves: a move that takes over a running one, the shortest time of a move,
//! and the region a shot shows.

use super::{REGION, close, glide, region_shot, sample, takeover_sample};
use crate::series_plan::{Event, Plan, Track, ZOOM_DETAIL, plan};

/// When every move of `made` starts and stops.
fn moves(made: &Plan) -> Vec<(u64, u64)> {
    made.segments.iter().map(|s| (s.start, s.stop)).collect()
}

/// The plan of the sample with `events` in place of its own.
fn planned(events: Vec<Event>) -> Plan {
    plan(&Track {
        events,
        ..sample()
    })
}

#[test]
fn a_move_that_takes_over_a_running_one_keeps_its_time_and_never_jerks() {
    let made = plan(&takeover_sample());
    assert_eq!(moves(&made), [(1000, 2000), (1600, 2100)]);
    let end = made.camera_at(2100.0);
    assert!(close(end, 1300.0, 550.0, 2.0), "{end:?}");
    for ms in 1000..2100_u32 {
        let here = made.camera_at(f64::from(ms)).x;
        let next = made.camera_at(f64::from(ms + 1)).x;
        assert!((next - here).abs() < 1.0, "at {ms} ms: {here} to {next}");
    }
}

#[test]
fn a_field_with_one_digit_gets_a_whole_move() {
    let made = planned(vec![
        glide(1000, 1600, 1574.0, 667.0),
        Event::Type {
            from_ms: 1700,
            to_ms: 1760,
            x: 1574.0,
            y: 667.0,
        },
    ]);
    assert_eq!(moves(&made), [(1000, 1600), (1700, 2050)]);
}

#[test]
fn a_later_move_that_ends_first_keeps_the_camera() {
    let made = planned(vec![
        region_shot(1000, REGION),
        glide(1100, 1200, 1300.0, 340.0),
    ]);
    assert_eq!(moves(&made), [(1000, 2000), (1100, 1450)]);
    for ms in [1450.0, 1500.0, 2500.0] {
        let camera = made.camera_at(ms);
        assert!(close(camera, 1300.0, 550.0, 2.0), "at {ms} ms: {camera:?}");
    }
}

/// The events of a recording, and the start and end of every move they give.
type Case = (Vec<Event>, &'static [(u64, u64)]);

#[test]
fn every_move_has_its_shortest_time_and_the_order_of_the_log() {
    let to_field = |from, to| glide(from, to, 1574.0, 667.0);
    let cases: [Case; 5] = [
        (vec![to_field(1000, 1349)], &[(1000, 1350)]),
        (vec![to_field(1000, 1350)], &[(1000, 1350)]),
        (vec![to_field(1000, 1351)], &[(1000, 1351)]),
        // The same target again adds nothing.
        (
            vec![to_field(1000, 1600), to_field(1200, 1300)],
            &[(1000, 1600)],
        ),
        // A shot logged with an earlier time starts with the move before it.
        (
            vec![to_field(1000, 1600), region_shot(900, REGION)],
            &[(1000, 1600), (1000, 1350)],
        ),
    ];
    for (events, expected) in cases {
        let made = planned(events.clone());
        assert_eq!(moves(&made), expected, "{events:?}");
    }
}

#[test]
fn a_region_shot_shows_its_whole_region() {
    struct Case {
        region: [f64; 4],
        x: f64,
        y: f64,
        zoom: f64,
    }
    for case in [
        Case {
            region: [65.0, 145.0, 848.0, 888.0],
            x: 489.0,
            y: 540.0,
            zoom: 1080.0 / 848.0,
        },
        Case {
            region: [0.0, 0.0, 1920.0, 400.0],
            x: 960.0,
            y: 540.0,
            zoom: 0.5625,
        },
        Case {
            region: [1500.0, 300.0, 200.0, 100.0],
            x: 1600.0,
            y: 480.0,
            zoom: ZOOM_DETAIL,
        },
        Case {
            region: [900.0, 0.0, 100.0, 1080.0],
            x: 950.0,
            y: 540.0,
            zoom: 1920.0 / 1080.0,
        },
    ] {
        let [left, top, width, height] = case.region;
        let camera = planned(vec![region_shot(1000, case.region)]).camera_at(11_000.0);
        assert!(
            close(camera, case.x, case.y, case.zoom),
            "{:?}: {camera:?}",
            case.region
        );
        let (half_w, half_h) = (540.0 / camera.zoom, 960.0 / camera.zoom);
        assert!(camera.x - half_w <= left + 1e-6, "{camera:?}");
        assert!(camera.x + half_w >= left + width - 1e-6, "{camera:?}");
        assert!(camera.y - half_h <= top + 1e-6, "{camera:?}");
        assert!(camera.y + half_h >= top + height - 1e-6, "{camera:?}");
    }
}
