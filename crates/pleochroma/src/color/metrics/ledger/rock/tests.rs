//! The rock stack on the Plate and the Roof, on ledgers written by hand, and against views
//! rated one by one.

use super::{
    super::{
        LeafKind, LeafPaths, LedgerSink,
        pose::{trace_anchored_ledger, trace_pose_ledger},
        test_stones::{designs, plate, roof, roof_middle_cells, table_up_ledger},
    },
    *,
};
use crate::{
    color::metrics::{ROCK_DEG, STANDARD_HEAD_DEG},
    optics::{materials::GemMaterial, raytracer::camera::FACE_UP_PITCH},
};

const GRID: u16 = 24;

fn table_up() -> PoseFrame {
    PoseFrame::of(0.0, FACE_UP_PITCH)
}

fn tilted() -> f32 {
    FACE_UP_PITCH - 40.0_f32.to_radians()
}

/// The central ledger and the turns of the view at `yaw` and `pitch`.
fn traced(
    eval: &PreparedEval<'_>,
    yaw: f32,
    pitch: f32,
    rock_deg: f32,
    threads: Option<usize>,
) -> (Ledger, RockTurns) {
    let center = trace_pose_ledger(eval, yaw, pitch, GRID, threads, false).expect("a solid");
    let turns = trace_rock_turns(eval, &center, rock_deg, threads).expect("a solid");
    (center, turns)
}

fn standard_lightness(center: &Ledger, turns: &RockTurns) -> RockLightness {
    let stack = RockStack { center, turns };
    rock_lightness(&stack, &Sky::standard(), Head::soft(STANDARD_HEAD_DEG))
}

/// The entries of the Roof's middle cells away from the edges of the table, where a ray of a
/// turned view still meets both slopes: columns 8 to 15 of 24.
fn middle() -> Vec<usize> {
    let cells: Vec<usize> = roof_middle_cells(GRID)
        .into_iter()
        .filter(|&(i, _)| (8..16).contains(&i))
        .map(|(i, j)| usize::from(j) * usize::from(GRID) + usize::from(i))
        .collect();
    assert!(cells.len() >= 32, "{} middle cells", cells.len());
    cells
}

/// The five values of the cell `at`.
fn values(lightness: &RockLightness, at: usize) -> [f32; 5] {
    std::array::from_fn(|view| lightness.poses[view][at].expect("a value on the middle cells"))
}

fn mean_swing_pct(lightness: &RockLightness, cells: &[usize]) -> f32 {
    let sum: f32 = cells
        .iter()
        .map(|&at| {
            let five = values(lightness, at);
            let high = five.into_iter().fold(f32::MIN, f32::max);
            let low = five.into_iter().fold(f32::MAX, f32::min);
            high - low
        })
        .sum();
    100.0 * sum / f32::from(u16::try_from(cells.len()).expect("few cells"))
}

/// A plate reflects and passes its light straight back into the head at every rock of 3
/// degrees, so no spot changes. Fails when the turned views are read as other cells of the
/// stone, or when a view is read without its head.
#[test]
fn the_plate_does_not_scintillate() {
    let stone = plate(1.54);
    let eval = stone.prepare();
    let (center, turns) = traced(&eval, 0.0, FACE_UP_PITCH, ROCK_DEG, None);
    let lightness = standard_lightness(&center, &turns);
    // The plate fills its square: every cell is on the stone in all five views.
    assert_eq!(lightness.counts(), (576, 576));
    let figure = scintillation_pct(&lightness).expect("cells in common");
    assert!(figure < 0.5, "{figure}");
}

/// The Roof returns light along the line of sight under a tilt across its ridge and at
/// twice the tilt under one along it. At 3 degrees every return stays inside the head of 16
/// degrees; at 10 degrees the two views along the ridge return it at 20 degrees, outside.
/// Fails when the four turns are not two about each axis, or the rock angle is not used.
#[test]
fn the_roof_swings_where_the_head_edge_is_crossed() {
    let stone = roof(1.54);
    let eval = stone.prepare();
    let cells = middle();
    let (center, turns) = traced(&eval, 0.0, FACE_UP_PITCH, ROCK_DEG, None);
    let calm = mean_swing_pct(&standard_lightness(&center, &turns), &cells);
    assert!(calm < 0.5, "{calm}");
    let (center, turns) = traced(&eval, 0.0, FACE_UP_PITCH, 10.0, None);
    let swinging = mean_swing_pct(&standard_lightness(&center, &turns), &cells);
    assert!(swinging > 80.0, "{swinging}");
}

/// The figure of a faceted stone lies between 0 and 100 and is above 0. Fails when the
/// swing is summed without its mean or the views are all one view.
#[test]
fn scintillation_is_between_zero_and_one_hundred() {
    let material = GemMaterial::diamond();
    for (name, planes) in designs() {
        let eval = crate::color::metrics::ledger::pose::tests::prepare(&planes, &material);
        let (center, turns) = traced(&eval, 0.0, FACE_UP_PITCH, ROCK_DEG, None);
        let figure = scintillation_pct(&standard_lightness(&center, &turns)).expect("cells");
        assert!(figure > 0.0 && figure <= 100.0, "{name}: {figure}");
    }
}

/// The angle between two unit vectors, in degrees.
fn degrees_between(a: DVec3, b: DVec3) -> f64 {
    a.cross(b).length().atan2(a.dot(b)).to_degrees()
}

/// Each of the four eyes is 3 degrees from the central one, two in the plane of the eye
/// and `up`, two in the plane of the eye and `right`, to opposite sides. Fails on a turn
/// about a fixed axis of the stone, a wrong angle, two turns to one side or a negative zero.
#[test]
fn the_turned_poses_are_three_degrees_from_the_central_one() {
    for center in [PoseFrame::of(0.3, tilted()), table_up()] {
        let (frames, _) = turned_frames(center, ROCK_DEG);
        let eye = -center.forward;
        let eyes = frames.map(|frame| -frame.forward);
        for turned in eyes {
            let angle = degrees_between(eye, turned);
            assert!((angle - 3.0).abs() < 1.0e-4, "{angle}");
        }
        let [plus_r, minus_r, plus_u, minus_u] = eyes;
        // A turn about `right` keeps the eye square to `right`, one about `up` to `down`.
        assert!(plus_r.dot(center.right).abs() < 1.0e-12);
        assert!(minus_r.dot(center.right).abs() < 1.0e-12);
        assert!(plus_u.dot(center.down).abs() < 1.0e-12);
        assert!(minus_u.dot(center.down).abs() < 1.0e-12);
        assert!(plus_r.dot(center.down) * minus_r.dot(center.down) < 0.0);
        assert!(plus_u.dot(center.right) * minus_u.dot(center.right) < 0.0);
        for frame in frames {
            for axis in [frame.right, frame.down, frame.forward] {
                for part in axis.to_array() {
                    assert_ne!(part.to_bits(), (-0.0_f64).to_bits(), "{frame:?}");
                }
            }
        }
    }
}

/// Under a sky anchored to the viewer a turned view reads as that view rated by
/// itself, with its own eye as the zenith and the middle of the head. Fails when the leaves
/// are turned the wrong way, not turned, or read with the central eye unturned.
#[test]
fn under_a_viewer_sky_each_pose_is_rated_by_itself() {
    let stone = roof(1.54);
    let planes = crate::geometry::cuts::StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let brilliant = crate::color::metrics::ledger::pose::tests::prepare(&planes, &material);
    let plain = stone.prepare();
    let center_frame = PoseFrame::of(0.3, tilted());
    let sky = Sky::standard();
    let head = Head::soft(STANDARD_HEAD_DEG);
    let mut unturned_differs = false;
    for eval in [&plain, &brilliant] {
        let (center, turns) = traced(eval, 0.3, tilted(), ROCK_DEG, None);
        let lightness = standard_lightness(&center, &turns);
        let (frames, _) = turned_frames(center_frame, ROCK_DEG);
        for (view, frame) in (1..).zip(frames) {
            let alone =
                trace_anchored_ledger(eval, center_frame, frame, GRID, center.half, None, false)
                    .expect("a solid");
            for (at, cell) in alone.cells.iter().enumerate().filter(|(_, c)| c.on_stone) {
                let leaves = alone.leaves_of(cell);
                let read = |eye| cell_budget(leaves, cell.unresolved, &sky, eye, eye, head).b;
                // The CIE lightness, written out.
                let l_star = |y: f32| {
                    let y = f64::from(y.clamp(0.0, 1.0));
                    let l = if y > 0.008_856 {
                        116.0_f64.mul_add(y.cbrt(), -16.0)
                    } else {
                        903.3 * y
                    };
                    l / 100.0
                };
                let value = f64::from(lightness.poses[view][at].expect("a value"));
                let expected = l_star(read(alone.eye));
                assert!(
                    (value - expected).abs() < 1.0e-5,
                    "view {view} cell {at}: {value} {expected}"
                );
                unturned_differs |= (l_star(read(center.eye)) - expected).abs() > 0.01;
            }
        }
    }
    assert!(unturned_differs, "the eye of the view matters somewhere");
}

/// A lamp stays in the room while the stone rocks. The Roof's return and glare,
/// turned back, are at the central eye under `+u` and `-u` and 6 degrees from it otherwise:
/// towards `-z` under `+r` and `+z` under `-r`. Fails when the leaves are turned the wrong
/// way or not at all.
///
/// With a lamp of 2 degrees at the eye: the central view is white (glare and return, 1), and
/// both `r` views are black. Under `u` every second order of the internal reflection at the
/// table leaves toward the glare, so the eye gets `(1 - R0) / (1 + R0)` = 0.91351 for
/// `n = 1.54` (`R0` = 0.045198), lightness 0.96554. With the lamp 6 degrees toward `-z` only
/// `+r` is lit, and white.
#[test]
fn a_lamp_in_the_room_stays_in_the_room() {
    let stone = roof(1.54);
    let eval = stone.prepare();
    let (center, turns) = traced(&eval, 0.0, FACE_UP_PITCH, ROCK_DEG, None);
    let stack = RockStack {
        center: &center,
        turns: &turns,
    };
    let cos_lamp = 2.0_f32.to_radians().cos();
    let (sin, cos) = 6.0_f32.to_radians().sin_cos();
    for (lamp, expected) in [
        (Vec3::Y, [1.0, 0.0, 0.0, 0.965_54, 0.965_54]),
        (Vec3::new(0.0, cos, -sin), [0.0, 1.0, 0.0, 0.0, 0.0]),
    ] {
        let lightness = rock_lightness_by(&stack, |dir, down_facing| {
            if !down_facing && dir.dot(lamp) > cos_lamp {
                1.0
            } else {
                0.0
            }
        });
        for at in middle() {
            for (view, (value, wanted)) in values(&lightness, at).iter().zip(expected).enumerate() {
                assert!(
                    (value - wanted).abs() < 2.0e-3,
                    "lamp {lamp:?} cell {at} view {view}: {value}, not {wanted}"
                );
            }
        }
    }
}

/// The four turns are traced once each and the central view not again. Fails when the
/// stack traces its center a second time.
#[test]
fn the_central_pose_is_not_traced_again() {
    let stone = roof(1.54);
    let eval = stone.prepare();
    let center = trace_pose_ledger(&eval, 0.0, FACE_UP_PITCH, GRID, None, false).expect("a solid");
    let before = eval.pose_probe().requests().len();
    trace_rock_turns(&eval, &center, ROCK_DEG, None).expect("a solid");
    let requests = eval.pose_probe().requests();
    let (frames, _) = turned_frames(table_up(), ROCK_DEG);
    assert_eq!(&requests[before..], &frames);
}

/// The views do not depend on the number of threads, and on the shifted grid all five
/// move together. Fails when a turned view depends on the split, or a shifted stack holds a
/// center of the unshifted grid.
#[test]
fn the_stack_is_the_same_on_any_number_of_threads_and_shifts_as_one() {
    let stone = roof(1.54);
    let eval = stone.prepare();
    let (center, serial) = traced(&eval, 0.2, tilted(), ROCK_DEG, Some(1));
    let (_, parallel) = traced(&eval, 0.2, tilted(), ROCK_DEG, Some(4));
    for (one, four) in serial.ledgers.iter().zip(&parallel.ledgers) {
        assert_eq!(one, four);
    }
    let pose = PoseFrame::of(0.2, tilted());
    let (shifted, turns) =
        trace_rock_stack_shifted(&eval, pose, ROCK_DEG, GRID, Some(4)).expect("a solid");
    assert_eq!(shifted.half.to_bits(), center.half.to_bits());
    assert!(shifted != center, "the center moved with the grid");
    let (frames, rotations) = turned_frames(pose, ROCK_DEG);
    let [_, expected @ ..] =
        trace_stack_shifted(&eval, pose, &frames, GRID, Some(1), false).expect("a solid");
    assert_eq!(turns.rotations, rotations);
    for (turn, ledger) in turns.ledgers.iter().zip(&expected) {
        assert_eq!(turn, ledger);
    }
}

/// A plate looks the same from both sides of a rock. Fails when the difference is taken
/// between views that are not opposite ones, one of them the central one.
#[test]
fn rock_difference_of_the_plate_is_zero() {
    let stone = plate(1.54);
    let eval = stone.prepare();
    let (center, turns) = traced(&eval, 0.0, FACE_UP_PITCH, ROCK_DEG, None);
    let figure = rock_difference(&standard_lightness(&center, &turns)).expect("cells in common");
    assert!(figure < 0.5, "{figure}");
}

/// A pair of views differs by no more than the swing of all five. Fails when the two
/// pair differences are added without halving them.
#[test]
fn rock_difference_never_exceeds_scintillation() {
    let material = GemMaterial::diamond();
    for (name, planes) in designs() {
        let eval = crate::color::metrics::ledger::pose::tests::prepare(&planes, &material);
        let (center, turns) = traced(&eval, 0.0, FACE_UP_PITCH, ROCK_DEG, None);
        let lightness = standard_lightness(&center, &turns);
        let difference = rock_difference(&lightness).expect("cells");
        let swing = scintillation_pct(&lightness).expect("cells");
        assert!(
            difference > 0.0 && difference <= swing + 1.0e-4,
            "{name}: {difference} against {swing}"
        );
    }
}

/// The lightness of cells given as their five values, in the order center, `+r`, `-r`, `+u`,
/// `-u`.
fn held(cells: &[[f32; 5]], common: &[bool]) -> RockLightness {
    RockLightness {
        poses: std::array::from_fn(|view| cells.iter().map(|cell| Some(cell[view])).collect()),
        common: common.to_vec(),
    }
}

/// Fails when a pair holds the central view, the figure is the full swing, the axes are
/// not read alike, a difference has a sign, or a cell that is not common counts.
///
/// The first cell differs by 1 across `r` and not at all across `u`: 50. The second is only
/// bright in the central view: 0. Both swing by 1.
#[test]
fn opposite_pairs_are_not_full_swing() {
    let first = [0.5, 1.0, 0.0, 0.5, 0.5];
    let second = [1.0, 0.0, 0.0, 0.0, 0.0];
    let third = [0.0, 1.0, 0.0, 1.0, 0.0];
    let lightness = held(&[first, second, third], &[true, true, false]);
    assert_eq!(rock_difference(&lightness), Some(25.0));
    assert_eq!(scintillation_pct(&lightness), Some(100.0));
    for (cell, expected) in [
        (first, 50.0),
        (second, 0.0),
        // The same across the other axis, and with the signs turned.
        ([0.5, 0.5, 0.5, 1.0, 0.0], 50.0),
        ([0.5, 0.0, 1.0, 0.5, 0.5], 50.0),
        ([0.5, 0.5, 0.5, 0.0, 1.0], 50.0),
    ] {
        assert_eq!(
            rock_difference(&held(&[cell], &[true])),
            Some(expected),
            "{cell:?}"
        );
    }
    assert_eq!(rock_difference(&held(&[first], &[false])), None);
    assert_eq!(rock_difference(&held(&[[0.0; 5]], &[true])), Some(0.0));
}

/// One cell of a ledger written by hand: `None` misses the stone, `Some(weight)` sends that
/// share of its light into one direction.
fn written(cells: &[Option<f32>; 9]) -> Ledger {
    let mut ledger = table_up_ledger(3, 1.0, 1.0);
    for (at, cell) in (0_u16..).zip(cells) {
        let (i, j) = (at % 3, at / 3);
        match *cell {
            None => ledger.miss(i, j),
            Some(weight) => {
                let leaf = Leaf {
                    dir: Vec3::Y,
                    weight,
                    exit_cos: 1.0,
                    len: 0.0,
                    exit_facet: 0,
                    reflections: 0,
                    kind: LeafKind::Refracted,
                    down_facing: false,
                    ray: 0,
                    guest: false,
                    unsplit: false,
                    path_start: 0,
                    path_len: 0,
                };
                ledger.cell(i, j, &[leaf], &[] as &[LeafPaths], &[], 0.0);
            }
        }
    }
    ledger
}

fn lightness_of(views: &[[Option<f32>; 9]; 5]) -> RockLightness {
    let center = written(&views[0]);
    let turns = RockTurns {
        ledgers: std::array::from_fn(|turn| written(&views[turn + 1])),
        rotations: [DMat3::IDENTITY; 4],
    };
    let stack = RockStack {
        center: &center,
        turns: &turns,
    };
    rock_lightness_by(&stack, |_, _| 1.0)
}

/// The cells of the figure are those on the stone in all five views; a black hit counts,
/// a miss does not, a cell that is not finite in one view is on the stone and no sample, and
/// no common cell is no figure. Fails when a view is left out of the mask or of the swing.
///
/// Cell `k` of 0 to 4 misses in view `k` only. Cell 5 is black in every view, cell 6 is white
/// in the central view alone, cell 7 is white in all, cell 8 holds no number in view 2. So
/// four cells are common (5 to 8), three are samples, and their swings are 0, 1 and 0.
#[test]
fn common_mask_and_orientation() {
    let base = [
        Some(1.0),
        Some(1.0),
        Some(1.0),
        Some(1.0),
        Some(1.0),
        Some(0.0),
        Some(0.0),
        Some(1.0),
        Some(1.0),
    ];
    let mut views = [base; 5];
    for (view, cells) in views.iter_mut().enumerate() {
        cells[view] = None;
    }
    views[0][6] = Some(1.0);
    views[2][8] = Some(f32::NAN);
    let lightness = lightness_of(&views);
    assert_eq!(lightness.counts(), (4, 3));
    let figure = scintillation_pct(&lightness).expect("three samples");
    assert!((figure - 100.0 / 3.0).abs() < 1.0e-3, "{figure}");

    let black = lightness_of(&[[Some(0.0); 9]; 5]);
    assert_eq!(scintillation_pct(&black), Some(0.0));

    let mut apart = [[None; 9]; 5];
    for (view, cells) in apart.iter_mut().enumerate() {
        cells[view] = Some(1.0);
    }
    let apart = lightness_of(&apart);
    assert_eq!(apart.counts(), (0, 0));
    assert_eq!(scintillation_pct(&apart), None);
}
