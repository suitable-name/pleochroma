//! The ledger of the Plate and the Roof against the closed series of their returns.
//!
//! Every test sorts the cells of one view into bins by the paths of their leaves and asserts
//! how many went into each, so that no comparison can pass on an empty set. The counts come
//! from where the cells of the view lie on the stone.

use super::{
    CellRecord, Leaf, LeafKind, Ledger, PathEvent, PoseFrame, path_events, path_facet,
    pose::{trace_anchored_ledger, trace_pose_ledger},
    silhouette_half_extent,
    test_stones::{
        AnalyticStone, PLATE_BOTTOM, PLATE_TABLE, PLATE_WALLS, ROOF_ENDS, ROOF_SLOPES, ROOF_TABLE,
        plate, roof, roof_middle_cells,
    },
};
use crate::optics::raytracer::camera::FACE_UP_PITCH;

use PathEvent::{Passes, Reflects};

/// The grid every expected cell count is worked out for.
const GRID: u16 = 48;

/// The two indices of the normal-incidence series.
const INDICES: [f32; 2] = [1.54, 2.42];

/// How many cells of one view a test put where.
#[derive(Debug, Default, PartialEq, Eq)]
struct Bins {
    /// The ray of the cell misses the stone.
    missed: usize,
    /// The path the test is about, compared with its series.
    compared: usize,
    /// The light enters through a wall or meets one.
    walls: usize,
}

/// `R0 = ((n - 1) / (n + 1))^2`, the reflectance of a face at normal incidence.
fn normal_reflectance(n: f32) -> f64 {
    let n = f64::from(n);
    ((n - 1.0) / (n + 1.0)).powi(2)
}

fn close(value: f64, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (value - expected).abs() <= tolerance,
        "{what}: {value} against {expected}"
    );
}

/// The kept ledger of the view of the stone at yaw 0 and `pitch`.
fn view(stone: &AnalyticStone, pitch: f32) -> Ledger {
    let eval = stone.prepare();
    let ledger = trace_pose_ledger(&eval, 0.0, pitch, GRID, None, false).expect("a solid");
    assert_eq!(ledger.cells.len(), usize::from(GRID) * usize::from(GRID));
    ledger
}

/// The surfaces and events of the path of `leaf`.
fn met(ledger: &Ledger, cell: &CellRecord, leaf: &Leaf) -> Vec<(u16, PathEvent)> {
    path_events(ledger.path(cell, leaf)).collect()
}

/// Whether the path of any leaf of `cell` holds one of the `walls`.
fn meets(ledger: &Ledger, cell: &CellRecord, walls: &[u16]) -> bool {
    ledger.leaves_of(cell).iter().any(|leaf| {
        ledger
            .path(cell, leaf)
            .iter()
            .any(|&entry| walls.contains(&path_facet(entry)))
    })
}

/// The sum of the weights of the leaves of `cell` that `wanted` selects.
fn sum_of(ledger: &Ledger, cell: &CellRecord, wanted: impl Fn(&Leaf) -> bool) -> f64 {
    ledger
        .leaves_of(cell)
        .iter()
        .filter(|leaf| wanted(leaf))
        .map(|leaf| f64::from(leaf.weight))
        .sum()
}

/// The weight of the one leaf of `cell` whose path is `events`.
fn weight_of(ledger: &Ledger, cell: &CellRecord, events: &[(u16, PathEvent)]) -> f64 {
    let mut found = ledger
        .leaves_of(cell)
        .iter()
        .filter(|leaf| met(ledger, cell, leaf) == events);
    let leaf = found.next().expect("a leaf with this path");
    assert!(
        found.next().is_none(),
        "two leaves with the path {events:?}"
    );
    f64::from(leaf.weight)
}

/// A9/02, the Plate: fails when a return after the first is lost or booked to the wrong side,
/// or a face reflects another share than Fresnel's.
///
/// At normal incidence each face reflects `R0`. The glare is `R0`. Light leaves upward after an
/// odd number of reflections inside and downward after an even number, each time through the
/// two faces: up `(1-R0)^2 (R0 + R0^3 + ...) = R0 (1-R0) / (1+R0)`, down
/// `(1-R0)^2 (1 + R0^2 + ...) = (1-R0) / (1+R0)`. For n = 1.54 that is 0.045198, 0.041289 and
/// 0.913513; for 2.42 it is 0.172395, 0.121697 and 0.705908. A chain that stops at the first
/// return has no upward light; one that stops at the second is 0.021 short downward at 2.42.
///
/// Table-up every ray is vertical and enters the table: the square of the view reaches 1 % past
/// the Plate, so the outermost cell centers are still on it.
#[test]
fn the_plate_sends_its_light_where_the_series_says() {
    let back = [
        (PLATE_TABLE, Passes),
        (PLATE_BOTTOM, Reflects),
        (PLATE_TABLE, Passes),
    ];
    for n in INDICES {
        let r0 = normal_reflectance(n);
        let ledger = view(&plate(n), FACE_UP_PITCH);
        let mut bins = Bins::default();
        for cell in &ledger.cells {
            if !cell.on_stone {
                bins.missed += 1;
                continue;
            }
            if meets(&ledger, cell, &PLATE_WALLS) {
                bins.walls += 1;
                continue;
            }
            bins.compared += 1;
            let glare = sum_of(&ledger, cell, |leaf| leaf.kind == LeafKind::Glare);
            let up = sum_of(&ledger, cell, |leaf| {
                leaf.kind == LeafKind::Refracted && leaf.exit_facet == PLATE_TABLE
            });
            let down = sum_of(&ledger, cell, |leaf| {
                leaf.kind == LeafKind::Refracted && leaf.exit_facet == PLATE_BOTTOM
            });
            close(glare, r0, 2.0e-3, "glare");
            close(up, r0 * (1.0 - r0) / (1.0 + r0), 2.0e-3, "up");
            close(down, (1.0 - r0) / (1.0 + r0), 2.0e-3, "down");
            assert!(weight_of(&ledger, cell, &back) > 0.0);
        }
        let all = Bins {
            missed: 0,
            compared: 2304,
            walls: 0,
        };
        assert_eq!(bins, all, "n = {n}");
    }
}

/// A9/02, the Roof: fails when a total reflection leaks light, turns it wrongly or ends the
/// chain before the returns are complete.
///
/// A vertical ray meets a slope at 45 degrees, above the critical angle of both indices, runs
/// level to the other slope and goes straight up again. Only the table splits it, at normal
/// incidence: the glare is `R0` and everything else leaves upward,
/// `(1-R0)^2 (1 + R0 + R0^2 + ...) = 1 - R0`, 0.954802 for n = 1.54 and 0.827605 for 2.42.
/// The first return alone is `(1-R0)^2`, 0.043 and 0.143 short.
///
/// The square reaches 1 % past the half length 2 of the ridge, a half side of 2.02. The
/// columns with a center within the half width 1 are the 24 columns 12 to 35.
#[test]
fn the_roof_returns_everything_straight_up() {
    for n in INDICES {
        let r0 = normal_reflectance(n);
        let ledger = view(&roof(n), FACE_UP_PITCH);
        let mut bins = Bins::default();
        for (at, cell) in ledger.cells.iter().enumerate() {
            if !cell.on_stone {
                bins.missed += 1;
                continue;
            }
            if meets(&ledger, cell, &ROOF_ENDS) {
                bins.walls += 1;
                continue;
            }
            bins.compared += 1;
            let mut returned = 0.0;
            for leaf in ledger.leaves_of(cell) {
                if leaf.kind == LeafKind::Refracted {
                    assert!(leaf.dir.y > 0.9999, "n = {n}: {leaf:?}");
                    returned += f64::from(leaf.weight);
                }
            }
            close(returned, 1.0 - r0, 2.0e-3, "returned");
            let glare = sum_of(&ledger, cell, |leaf| leaf.kind == LeafKind::Glare);
            close(glare, r0, 2.0e-3, "glare");
            // The slope under the column of the cell is met first.
            let [left, right] = ROOF_SLOPES;
            let column = at % usize::from(GRID);
            let (first, second) = if column < usize::from(GRID / 2) {
                (left, right)
            } else {
                (right, left)
            };
            let round = [
                (ROOF_TABLE, Passes),
                (first, Reflects),
                (second, Reflects),
                (ROOF_TABLE, Passes),
            ];
            assert!(weight_of(&ledger, cell, &round) > 0.0);
        }
        let half_covered = Bins {
            missed: 1152,
            compared: 1152,
            walls: 0,
        };
        assert_eq!(bins, half_covered, "n = {n}");
    }
}

/// A9/03: fails when the chain takes the unpolarized mean at each hit, turns the polarization
/// wrongly between hits or orders the events of the returns wrongly.
///
/// At the tilt `atan(n)` the light meets every face of the Plate at Brewster's angle, outside
/// and inside: the p part is not reflected, the s part by `r = ((n^2-1)/(n^2+1))^2 = 0.165494`
/// for n = 1.54. The glare is `r/2`, the first leaf through the bottom `1/2 + (1-r)^2/2`, the
/// leaf back through the table `r (1-r)^2 / 2`: 0.082747, 0.848200 and 0.057625. The mean at
/// every hit would give `(1-r/2)^2 (r/2) = 0.069620` for the third.
///
/// Where the cells lie: the half side of the square is 4.04, a row `b` below the middle enters
/// the plane of the table at `z = b sqrt(1 + n^2) + n / 2`. The rows 9 to 33 enter the table,
/// the rows 34 to 38 the wall towards the eye, the other 18 rows miss. Inside, the light moves
/// `1 / n` towards -z per crossing, so it is back at the table before the far wall from
/// `z >= -4 + 2 / n` on: the rows 13 to 33, 21 rows of 48 cells. The rows 9 to 12 meet that
/// wall first.
#[test]
fn the_plate_at_brewsters_angle_keeps_its_polarization() {
    let n = 1.54_f32;
    let square = f64::from(n) * f64::from(n);
    let r = ((square - 1.0) / (square + 1.0)).powi(2);
    let through = (1.0 - r) * (1.0 - r);
    let mean_at_every_hit = (1.0 - r / 2.0).powi(2) * (r / 2.0);
    let glare = [(PLATE_TABLE, Reflects)];
    let bottom = [(PLATE_TABLE, Passes), (PLATE_BOTTOM, Passes)];
    let back = [
        (PLATE_TABLE, Passes),
        (PLATE_BOTTOM, Reflects),
        (PLATE_TABLE, Passes),
    ];

    let ledger = view(&plate(n), FACE_UP_PITCH - n.atan());
    let mut bins = Bins::default();
    for cell in &ledger.cells {
        if !cell.on_stone {
            bins.missed += 1;
            continue;
        }
        let returns = ledger
            .leaves_of(cell)
            .iter()
            .any(|leaf| met(&ledger, cell, leaf) == back);
        if !returns {
            assert!(meets(&ledger, cell, &PLATE_WALLS), "no return and no wall");
            bins.walls += 1;
            continue;
        }
        bins.compared += 1;
        close(weight_of(&ledger, cell, &glare), r / 2.0, 1.0e-4, "glare");
        let first = weight_of(&ledger, cell, &bottom);
        close(first, f64::midpoint(1.0, through), 1.0e-4, "bottom");
        let third = weight_of(&ledger, cell, &back);
        close(third, r * through / 2.0, 1.0e-4, "back");
        assert!(
            (third - mean_at_every_hit).abs() > 0.01,
            "{third} is the leaf of unpolarized means"
        );
    }
    let expected = Bins {
        missed: 864,
        compared: 1008,
        walls: 432,
    };
    assert_eq!(bins, expected);
}

/// A9/01: fails when the Roof is shorter than its stated ridge or the middle cells are not
/// those of the middle half of the ridge.
///
/// The middle cells are the 24 columns on the stone times the 24 rows within 1 of the middle.
/// Rocked by 10 degrees along the ridge, a ray enters the table 0.088 beside its cell and
/// moves 0.23 along z for each passage down and up (n = 1.54; 0.14 for 2.42). Three or four
/// passages are above the cutoff, so from within 1 of the middle it stays 0.4 short of the
/// ends at 2. The control: the two rows at the end the light runs towards, whose rays enter
/// 0.11 and 0.19 from it, do meet that wall, 48 cells.
#[test]
fn the_middle_cells_of_the_roof_meet_no_end_wall() {
    let middle = roof_middle_cells(GRID);
    assert_eq!(middle.len(), 576);
    let center = PoseFrame::of(0.0, FACE_UP_PITCH);
    let rock = 10.0_f32.to_radians();
    for n in INDICES {
        let stone = roof(n);
        let eval = stone.prepare();
        let half = silhouette_half_extent(eval.outline(), center);
        for pitch in [FACE_UP_PITCH - rock, FACE_UP_PITCH + rock] {
            let pose = PoseFrame::of(0.0, pitch);
            let ledger = trace_anchored_ledger(&eval, center, pose, GRID, half, None, false)
                .expect("a solid");
            let mut clear = 0;
            for &(i, j) in &middle {
                let cell = &ledger.cells[usize::from(j) * usize::from(GRID) + usize::from(i)];
                assert!(cell.on_stone, "cell ({i}, {j})");
                assert!(!meets(&ledger, cell, &ROOF_ENDS), "cell ({i}, {j})");
                clear += 1;
            }
            assert_eq!(clear, 576);
            let at_the_ends = ledger
                .cells
                .iter()
                .filter(|cell| cell.on_stone && meets(&ledger, cell, &ROOF_ENDS))
                .count();
            assert!(at_the_ends >= 48, "n = {n}: {at_the_ends}");
        }
    }
}
