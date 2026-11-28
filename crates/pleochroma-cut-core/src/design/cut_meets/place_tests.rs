//! The tests of [`MeetPlace`]: where the points of each tier's meet lie, on the published
//! Pentalume and on synthetic targets for the cases a real design has no tier for.

use super::{CutMeet, CutWalk, GirdleLevel, MeetPlace, Target};
use crate::{design::Design, preform::PreformSpec};
use glam::DVec3;

/// The published Pentalume Sapphire (`designs/Pentalume_Sapphire/Pentalume_Sapphire.asc`),
/// whose depths are the meet-point re-issue's. Inlined verbatim, line endings aside.
const PENTALUME_REISSUE: &str = "\
GemCad 5.0
g 80 0
y 5 y
I 1.7680773735046387
H Pentalume Sapphire
H Designed by Niklas Gussek
a -44.6 0.7320997926 0 n P1_Five_broad_mains 16 32 48 64
a 90 1 0 n G1_Five_long_sides 16 32 48 64 G Set stone size.
a -41.9 0.7652954996 3 n P2_Ten_culet_splits 13 19 29 35 45 51 61 67 77
a 90 1.1280169178 8 n G2_Five_clipping_flats 24 40 56 72
a -44.4 0.8192817262 8 n P3_Five_corner_guards 24 40 56 72
a 37.9 0.6474728844 0 n C1_Five_broad_bezels 16 32 48 64
a 32 0.6334255166 8 n C2_Five_corner_bezels 24 40 56 72
a 29.9 0.5941508544 4 n C3_Ten_stars 12 20 28 36 44 52 60 68 76
a 0 0.3662153277 n Table
";

/// Pentalume's tiers, in the order the file stores them.
const P2: usize = 2;
const G2: usize = 3;
const P3: usize = 4;
const C2: usize = 6;
const C3: usize = 7;

/// The design the app opens a bare `.asc` file as: every tier pinned to its recorded depth.
fn pentalume() -> Design {
    let schedule =
        pleochroma_formats::asc::parse_asc(PENTALUME_REISSUE).expect("the fixture parses");
    let preform = PreformSpec::cylinder_for_schedule(&schedule, 3.0, 1.0, 3.0);
    Design::from_asc_schedule(preform, &schedule)
}

/// Where a design's tiers are cut to: P2 meets the culet on the axis, and P3, C2 and C3 are
/// cut to the level girdle. Every other tier is an anchor or has its own wording.
#[test]
fn pentalume_places_p2_at_the_centerpoint_and_three_tiers_at_the_girdle_line() {
    let design = pentalume();
    let solved = design.solve().expect("every tier is pinned");
    let meets = design.cut_meets(&solved).expect("the stone closes");
    assert_eq!(meets.place.len(), design.tiers.len());
    assert!(matches!(meets.tiers[P2], CutMeet::Meets(_)));
    assert_eq!(
        meets.place,
        [
            MeetPlace::Other,
            MeetPlace::Other,
            MeetPlace::Centerpoint,
            MeetPlace::Other,
            MeetPlace::GirdleLine,
            MeetPlace::Other,
            MeetPlace::GirdleLine,
            MeetPlace::GirdleLine,
            MeetPlace::Other,
        ]
    );
}

/// A target `x` off the axis at height `y`, formed by `tiers`.
fn target(x: f64, y: f64, tiers: &[usize]) -> Target {
    Target {
        point: DVec3::new(x, y, 0.0),
        tiers: tiers.to_vec(),
        planes: Vec::new(),
    }
}

/// Rule B on synthetic targets: it holds for points at the girdle line that each have a
/// girdle tier, and fails for a point without one, for points at two heights, for a tier in
/// `cut_in`, for a girdle tier, and when the design has no girdle level.
#[test]
fn the_level_girdle_rule_holds_only_when_all_four_conditions_do() {
    let design = pentalume();
    let solved = design.solve().expect("every tier is pinned");
    let walk = CutWalk::new(&design, &solved).expect("the stone closes");
    let level = design.girdle_level(&solved).expect("a girdle line");
    assert!(level.cut_in.is_empty(), "the re-issue's girdle is level");
    let tolerance = level.tolerance();
    // The bottom line, where a pavilion tier meets the girdle; G1 is tier 1, P1 tier 0.
    let bottom = level.bottom.0;
    let at_girdle = target(1.0, bottom, &[1, P2]);
    let also_girdle = target(0.5, bottom, &[0, 1, G2]);
    let off_girdle = target(0.5, bottom, &[0, P2]);
    let too_high = target(0.5, 2.0f64.mul_add(tolerance, bottom), &[0, 1]);

    let holds = |tier: usize, targets: &[&Target], level: Option<&GirdleLevel>| {
        walk.meets_on_girdle_line(tier, targets, level)
    };
    assert!(holds(P3, &[&at_girdle, &also_girdle], Some(&level)));
    // One girdle corner and one pavilion meet: the list stays.
    assert!(!holds(P3, &[&at_girdle, &off_girdle], Some(&level)));
    // Two heights.
    assert!(!holds(P3, &[&at_girdle, &too_high], Some(&level)));
    // A tier that cuts into the girdle.
    let mut cutting_in = level.clone();
    cutting_in.cut_in = vec![P3];
    assert!(!holds(P3, &[&at_girdle, &also_girdle], Some(&cutting_in)));
    // A girdle tier keeps its own wording.
    assert!(!holds(G2, &[&at_girdle, &also_girdle], Some(&level)));
    // No girdle level, no such row.
    assert!(!holds(P3, &[&at_girdle, &also_girdle], None));
    // A crown tier is judged against the top line.
    let top = level.top.1;
    let crown_at_girdle = target(1.0, top, &[1, C2]);
    assert!(holds(C3, &[&crown_at_girdle], Some(&level)));
    assert!(!holds(C3, &[&at_girdle], Some(&level)));
}
