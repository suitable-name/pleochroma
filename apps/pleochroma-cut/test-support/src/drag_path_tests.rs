//! Tests of the path of a filmed drag (`drag_path`).

use crate::drag_path::DragPath;
use std::time::Duration;

/// One drag: how far, at which frame rate, and what it must take.
struct Case {
    way: f32,
    fps: u32,
    time_ms: u64,
    moves: usize,
}

fn case(way: f32, fps: u32, time_ms: u64, moves: usize) -> Case {
    Case {
        way,
        fps,
        time_ms,
        moves,
    }
}

fn check(path: &DragPath, end: (f32, f32), time_ms: u64, moves: usize, what: &str) {
    let steps: Vec<_> = path.moves(|t| t).collect();
    assert_eq!(path.time(), Duration::from_millis(time_ms), "{what}");
    assert_eq!(steps.len(), moves, "{what}");
    let sum: Duration = steps.iter().map(|step| step.0).sum();
    assert_eq!(sum, path.time(), "{what}");
    assert_eq!(steps.last().map(|step| step.1), Some(path.end()), "{what}");
    assert_eq!(path.end(), end, "{what}");
}

#[test]
fn a_drag_is_one_eased_movement() {
    let cases = [
        case(0.0, 30, 100, 1),
        case(0.9, 30, 100, 1),
        case(1.0, 30, 700, 21),
        case(50.0, 24, 700, 17),
        case(50.0, 30, 700, 21),
        case(50.0, 60, 700, 42),
        case(60.0, 30, 700, 21),
        case(61.0, 30, 702, 22),
        case(600.0, 30, 1600, 48),
        case(840.0, 30, 2000, 60),
        case(5000.0, 30, 2000, 60),
        case(5000.0, 60, 2000, 120),
        case(50.0, 0, 700, 1),
    ];
    for Case {
        way,
        fps,
        time_ms,
        moves,
    } in cases
    {
        let end = (100.0 + way, 100.0);
        let path = DragPath::new((100.0, 100.0), end, fps);
        check(&path, end, time_ms, moves, &format!("{way} px at {fps}"));
    }
    let slanted = DragPath::new((0.0, 0.0), (300.0, 400.0), 30);
    check(&slanted, (300.0, 400.0), 1433, 43, "slanted");

    let first: Vec<u128> = DragPath::new((100.0, 100.0), (150.0, 100.0), 30)
        .moves(|t| t)
        .take(3)
        .map(|step| step.0.as_millis())
        .collect();
    assert_eq!(first, [33, 34, 33]);
}

#[test]
fn a_turn_of_less_than_a_pixel_is_one_short_move() {
    let path = DragPath::new((400.0, 300.0), (400.3, 300.0), 30);
    let moves: Vec<_> = path.moves(|t| t).collect();
    assert_eq!(moves, [(Duration::from_millis(100), (400.3, 300.0))]);
    assert_eq!(path.time(), Duration::from_millis(100));
}

/// The lengths of the steps between the points of a 60 px drag to the right.
fn steps(ease: fn(f32) -> f32) -> Vec<f32> {
    let path = DragPath::new((100.0, 100.0), (160.0, 100.0), 30);
    let mut before = 100.0_f32;
    path.moves(ease)
        .map(|(_, point)| {
            assert!((point.1 - 100.0).abs() < 0.001, "{point:?}");
            let step = point.0 - before;
            before = point.0;
            step
        })
        .collect()
}

#[test]
fn the_way_of_a_drag_follows_the_ease() {
    let straight = steps(|t| t);
    assert_eq!(straight.len(), 21);
    for step in straight {
        assert!((step - 60.0 / 21.0).abs() < 0.001, "{step}");
    }

    let cubic = steps(|t| {
        if t < 0.5 {
            4.0 * t.powi(3)
        } else {
            1.0 - (-2.0f32).mul_add(t, 2.0).powi(3) / 2.0
        }
    });
    assert_eq!(cubic.len(), 21);
    assert!(cubic.iter().all(|step| *step > 0.0), "{cubic:?}");
    for pair in cubic[..11].windows(2) {
        assert!(pair[1] >= pair[0] - 0.001, "{cubic:?}");
    }
    for pair in cubic[10..].windows(2) {
        assert!(pair[1] <= pair[0] + 0.001, "{cubic:?}");
    }
}
