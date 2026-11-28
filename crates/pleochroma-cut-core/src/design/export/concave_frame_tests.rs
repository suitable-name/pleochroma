//! Tests for the two concave frames of [`super::concave_frame`]: the tie-break of the
//! contact point under `v0` and `v1`, and the symmetry the `v1` rule gives.

use super::concave_frame::{
    ConcaveFrame, contact_point_in, dop_frame, primitive_for, stone_width, support_vertex_in,
    tool_axis, tool_centre,
};
use crate::design::Design;
use core::fmt::Write as _;
use glam::DVec3;
use pleochroma::geometry::{stone_metrics::measure_solid_with_vertices, tool::ToolPrimitive};
use pleochroma_formats::native::design::{CONCAVE_FRAME_V0, CONCAVE_FRAME_V1};

fn close(a: DVec3, b: DVec3, tol: f64) -> bool {
    (a - b).length() <= tol
}

/// `|x|, |y|, |z| <= 1`.
fn cube() -> Vec<(DVec3, f64)> {
    vec![
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 1.0),
        (DVec3::NEG_Y, 1.0),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ]
}

/// Guards against a silent frame bump: a new design is `v1`, a stored `v0` stays `v0`, and
/// the reader names exactly these two strings.
#[test]
fn the_frames_are_v0_and_v1_and_a_new_design_is_v1() {
    assert_eq!(CONCAVE_FRAME_V0, "v0");
    assert_eq!(CONCAVE_FRAME_V1, "v1");
    assert_eq!(ConcaveFrame::default(), ConcaveFrame::V1);
    assert_eq!(ConcaveFrame::from_file_str("v0"), Some(ConcaveFrame::V0));
    assert_eq!(ConcaveFrame::from_file_str("v1"), Some(ConcaveFrame::V1));
    for other in ["", "v2", "V1", " v1", "v0 "] {
        assert_eq!(ConcaveFrame::from_file_str(other), None, "{other:?}");
    }
    // The frozen fixture is a stored design of the first frame.
    assert_eq!(Design::concave_fixture().concave_frame, ConcaveFrame::V0);
}

/// `v1` breaks a tie in the placement's own frame: the same four tied corners give the
/// corner the frame names, and `v0` ignores the frame.
#[test]
fn v1_breaks_the_tie_in_the_placements_own_frame() {
    let planes = cube();
    let (_, vertices) = measure_solid_with_vertices(&planes).expect("closes");
    let up = DVec3::Y;
    let smallest_x_then_z = (DVec3::X, DVec3::Z, up);
    let largest_x_then_z = (DVec3::NEG_X, DVec3::NEG_Z, up);
    let z_first = (DVec3::Z, DVec3::X, up);
    let pick = |frame, dop| support_vertex_in(frame, &vertices, dop, 2.0).expect("vertices");
    let low = DVec3::new(-1.0, 1.0, -1.0);
    let high = DVec3::new(1.0, 1.0, 1.0);
    assert!(close(pick(ConcaveFrame::V1, smallest_x_then_z), low, 1e-9));
    assert!(close(pick(ConcaveFrame::V1, largest_x_then_z), high, 1e-9));
    assert!(close(pick(ConcaveFrame::V1, z_first), low, 1e-9));
    // `u` decides before `v`: with `u = -z` the largest z comes first and `v = -x` takes
    // the largest x of the two corners left.
    let reversed = (DVec3::NEG_Z, DVec3::NEG_X, up);
    assert!(close(pick(ConcaveFrame::V1, reversed), high, 1e-9));
    // `v0` is the lexicographic corner whatever the frame says.
    for dop in [smallest_x_then_z, largest_x_then_z, z_first, reversed] {
        assert!(close(pick(ConcaveFrame::V0, dop), low, 1e-9), "{dop:?}");
    }
    let touched = contact_point_in(ConcaveFrame::V1, &planes, largest_x_then_z);
    assert!(touched.is_some_and(|p| close(p, high, 1e-9)));
    assert_eq!(
        support_vertex_in(ConcaveFrame::V1, &[], smallest_x_then_z, 1.0),
        None
    );
}

/// A concave tier gets tools that share the stone's symmetry under `v1`. The fixture's stone
/// is 4-fold: its pavilion facets alternate between 42 and 38 degrees. So of the eight Groove
/// tools (indices 0, 2, .. 14 of 16) each is the tool two places before it turned by 90
/// degrees about the girdle axis, while a tool and its direct neighbor sit on different
/// facets and are no images of each other. Under `v0` the tie-break in world coordinates puts
/// the tools at different corners of their facets.
#[test]
fn v1_places_the_groove_tools_with_the_symmetry_of_the_stone() {
    // The largest distance between a Groove tool and the tool two places before it, both
    // turned back to index 0.
    let spread = |frame: ConcaveFrame| {
        let tools = groove_tools(frame);
        print_frame_report(frame, &tools);
        let first = &tools[0];
        for (tool, k) in tools.iter().zip(0_u8..) {
            assert_eq!(tool.kind, first.kind, "tool {k}");
            assert_eq!(tool.profile, first.profile, "tool {k}");
        }
        (2_u8..8).fold(0.0_f64, |worst, k| worst.max(tool_gap(&tools, k, k - 2)))
    };
    println!("{}", stone_report());
    // Both frames are measured before either assertion, so a failure shows both.
    let (spread_v1, spread_v0) = (spread(ConcaveFrame::V1), spread(ConcaveFrame::V0));
    println!("largest gap to the tool two places before: v1 {spread_v1:.9}, v0 {spread_v0:.9}");
    assert!(
        spread_v1 <= 1e-6,
        "under v1 each tool is the tool two places before it turned by 90 degrees"
    );
    assert!(
        spread_v0 > 1e-3,
        "under v0 the tools of a symmetric tier are not symmetric"
    );
}

/// The eight Groove tools of the fixture under `frame`, in index order.
fn groove_tools(frame: ConcaveFrame) -> Vec<ToolPrimitive> {
    let mut design = Design::concave_fixture();
    design.concave_frame = frame;
    let solved = design.solve().expect("the fixture pins every mast");
    let (mut tools, placements) = design
        .concave_tools_from_solved(&solved)
        .expect("the fixture resolves");
    assert!(placements[..8].iter().all(|&(tier, _)| tier == 0));
    tools.truncate(8);
    tools
}

/// Turns the `(x, y, z)` part of `lane` back by `degrees` about Y, the way the wheel's
/// azimuth turns (index 0 on +X, index 4 of 16 on +Z).
fn turned_back(lane: [f32; 4], degrees: f64) -> [f64; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let [x, y, z] = [lane[0], lane[1], lane[2]].map(f64::from);
    [
        f64::mul_add(z, sin, x * cos),
        y,
        f64::mul_add(z, cos, -x * sin),
    ]
}

/// The largest coordinate difference of origin and axis between tool `a` turned back by
/// `a * 45` degrees and tool `b` turned back by `b * 45` degrees: zero when tool `a` is
/// tool `b` turned by `(a - b) * 45` degrees.
fn tool_gap(tools: &[ToolPrimitive], a: u8, b: u8) -> f64 {
    let (tool_a, tool_b) = (&tools[usize::from(a)], &tools[usize::from(b)]);
    let mut worst = 0.0_f64;
    for (here, there) in [(tool_a.origin, tool_b.origin), (tool_a.axis, tool_b.axis)] {
        let turned = turned_back(here, f64::from(a) * 45.0);
        let wanted = turned_back(there, f64::from(b) * 45.0);
        for (p, q) in turned.into_iter().zip(wanted) {
            worst = worst.max((p - q).abs());
        }
    }
    worst
}

/// The tier list of the fixture's stone: angle and indices of every tier.
fn stone_report() -> String {
    let design = Design::concave_fixture();
    let mut text = format!(
        "stone: gear teeth {}, reference angle {:?}\n",
        design.meta.gear_teeth, design.meta.gear_reference_angle
    );
    for (i, tier) in design.tiers.iter().enumerate() {
        let _ = writeln!(
            text,
            "  tier {i}: angle {:.6} name {:?} indices {:?}",
            tier.angle_deg, tier.name, tier.indices
        );
    }
    text
}

/// Prints each tool as stored and turned back, then the gaps to tool 0, to tool `k - 2`
/// (turned by 90 degrees) and to tool `k - 4` (turned by 180 degrees).
fn print_frame_report(frame: ConcaveFrame, tools: &[ToolPrimitive]) {
    println!("=== frame {frame:?} ===");
    for (tool, k) in tools.iter().zip(0_u8..) {
        let degrees = f64::from(k) * 45.0;
        println!("tool {k}: kind {} profile {:?}", tool.kind, tool.profile);
        println!("  origin {:.9?} axis {:.9?}", tool.origin, tool.axis);
        println!(
            "  origin turned back {:.9?} axis turned back {:.9?}",
            turned_back(tool.origin, degrees),
            turned_back(tool.axis, degrees)
        );
    }
    let (mut worst_0, mut worst_2, mut worst_4) = (0.0_f64, 0.0_f64, 0.0_f64);
    for k in 1_u8..8 {
        let vs_0 = tool_gap(tools, k, 0);
        let vs_2 = k.checked_sub(2).map(|j| tool_gap(tools, k, j));
        let vs_4 = k.checked_sub(4).map(|j| tool_gap(tools, k, j));
        println!(
            "tool {k}: gap to tool 0 {vs_0:.9}, to tool k-2 {vs_2:.9?}, to tool k-4 {vs_4:.9?}"
        );
        worst_0 = worst_0.max(vs_0);
        worst_2 = worst_2.max(vs_2.unwrap_or(0.0));
        worst_4 = worst_4.max(vs_4.unwrap_or(0.0));
    }
    println!(
        "largest gap to tool 0 {worst_0:.9}; to tool k-2 {worst_2:.9}; to tool k-4 {worst_4:.9}"
    );
}

/// A `v0` design resolves to the tools the first frame gave: the lexicographic corner of the
/// tied vertices, through the loose-tier resolver as well.
#[test]
fn a_v0_design_resolves_to_the_lexicographic_corner_tools() {
    let mut design = Design::concave_fixture();
    design.concave_frame = ConcaveFrame::V0;
    let solved = design.solve().expect("the fixture pins every mast");
    let planes = design.planes_from_solved(&solved);
    let (metrics, vertices) = measure_solid_with_vertices(&planes).expect("closes");
    let width = stone_width(&metrics);
    let (tools, placements) = design
        .concave_tools_from_planes(&planes)
        .expect("the fixture resolves");
    assert_eq!(tools.len(), 12);
    for (tool, &(tier_index, placement)) in tools.iter().zip(&placements) {
        let tier = &design.concave_tiers[tier_index];
        let frame = dop_frame(
            tier.angle_deg,
            tier.indices[placement],
            design.meta.gear_reference_angle,
            design.meta.gear_teeth,
        );
        let c0 = support_vertex_in(ConcaveFrame::V0, &vertices, frame, width).expect("vertices");
        let expected = primitive_for(
            tier,
            tool_centre(c0, width, frame, tier.displacement),
            tool_axis(tier, frame),
            width,
        );
        assert_eq!(*tool, expected, "tier {tier_index} placement {placement}");
    }
    let (loose, _) = super::resolve_tiers_on_planes_in(
        ConcaveFrame::V0,
        &planes,
        &design.concave_tiers,
        design.meta.gear_teeth,
        design.meta.gear_reference_angle,
    )
    .expect("the fixture's tiers resolve");
    assert_eq!(
        loose, tools,
        "loose tiers under v0 are placed by the v0 rule"
    );
    let mut v1 = design;
    v1.concave_frame = ConcaveFrame::V1;
    assert_ne!(
        v1.concave_tools_from_planes(&planes).expect("resolves").0,
        tools,
        "the two frames place the tools of the fixture differently"
    );
}
