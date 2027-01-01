//! Tests for the two concave frames of [`super::concave_frame`]: the tie-break of the
//! contact point under `v0` and `v1`, and the symmetry the `v1` rule gives.

use super::concave_frame::{
    ConcaveFrame, contact_point_in, dop_frame, primitive_for, stone_width, support_vertex_in,
    tool_axis, tool_centre,
};
use crate::design::Design;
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
fn breaks_the_tie_in_the_placements_own_frame() {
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
fn places_the_groove_tools_with_the_symmetry_of_the_stone() {
    // The largest distance between a Groove tool and the tool two places before it, both
    // turned back to index 0.
    let spread = |frame: ConcaveFrame| {
        let tools = groove_tools(frame);
        let first = &tools[0];
        for (tool, k) in tools.iter().zip(0_u8..) {
            assert_eq!(tool.kind, first.kind, "tool {k}");
            assert_eq!(tool.profile, first.profile, "tool {k}");
        }
        (2_u8..8).fold(0.0_f64, |worst, k| worst.max(tool_gap(&tools, k, k - 2)))
    };
    let (spread_v1, spread_v0) = (spread(ConcaveFrame::V1), spread(ConcaveFrame::V0));
    assert!(
        spread_v1 <= 1e-6,
        "under v1 each tool is the tool two places before it turned by 90 degrees: {spread_v1}"
    );
    assert!(
        spread_v0 > 1e-3,
        "under v0 the tools of a symmetric tier are not symmetric: {spread_v0}"
    );
}

/// The four Dimple tools (a sphere at indices 0, 4, 8, 12 of 16, one per quarter turn)
/// are one tool turned by 90 degrees each under `v1`. The dimple's tied corners are equal in
/// `x` and `y` exactly, so only the tie-break decides between them; under `v1` their origins
/// agree to `1e-6` after turning back by `k * 90` degrees. A plunged ball has no axis of its own
/// (`ToolPrimitive::ball` keeps `+Z`), so the four share one axis.
#[test]
fn places_the_dimple_tools_with_the_symmetry_of_the_stone() {
    let mut design = Design::concave_fixture();
    design.concave_frame = ConcaveFrame::V1;
    let solved = design.solve().expect("the fixture pins every mast");
    let (tools, placements) = design
        .concave_tools_from_solved(&solved)
        .expect("the fixture resolves");
    let dimples: Vec<&ToolPrimitive> = tools
        .iter()
        .zip(&placements)
        .filter(|&(_, &(tier, _))| tier == 1)
        .map(|(tool, _)| tool)
        .collect();
    assert_eq!(dimples.len(), 4, "the four dimple placements");
    for (tool, k) in dimples.iter().zip(0_u8..) {
        let degrees = f64::from(k) * 90.0;
        assert_eq!(tool.kind, dimples[0].kind, "dimple {k}");
        assert_eq!(
            tool.axis, dimples[0].axis,
            "dimple {k}: one constant ball axis"
        );
        let turned = turned_back(tool.origin, degrees);
        let wanted = turned_back(dimples[0].origin, 0.0);
        for (p, q) in turned.into_iter().zip(wanted) {
            assert!(
                (p - q).abs() <= 1e-6,
                "dimple {k}: {turned:?} vs {wanted:?}"
            );
        }
    }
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
            design.meta.gear_index_offset,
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
        design.meta.gear_index_offset,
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
