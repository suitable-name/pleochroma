//! The concave-tool check (check 6) against a straightforward reference without pruning.
//!
//! The reference builds every mesh from all the stone planes and all the tool planes, and
//! pre-tests each pair of tools with two bounding spheres. The pruned check must give the
//! same warnings on the fixtures and on hand-made stones covering every kind of warning.
//! The reference never reports `ToolEnclosed`, so that warning is left out of the comparison.

use super::*;
use crate::{
    design::{
        Design,
        concave_frame::{dop_frame, support_vertex_in},
    },
    manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
};
use core::fmt::Write as _;
use glam::Vec3;
use pleochroma::geometry::{stone_metrics::measure_solid_with_vertices, tool::ToolSweep};

/// A sphere that certainly contains `tool` with its sweep: centre, and the sum of its
/// largest radius, half-length and half-stroke.
fn reference_bounding_sphere(tool: &ToolPrimitive) -> (DVec3, f64) {
    let centre = DVec3::new(
        f64::from(tool.origin[0]),
        f64::from(tool.origin[1]),
        f64::from(tool.origin[2]),
    );
    let radius = tool.origin[3].max(tool.profile[0]).max(tool.profile[1]);
    (centre, f64::from(radius + tool.axis[3] + tool.profile[2]))
}

/// The smallest and the largest corner of the box around `vertices`.
fn reference_extents(vertices: &[DVec3]) -> (DVec3, DVec3) {
    let lo = vertices
        .iter()
        .fold(DVec3::splat(f64::INFINITY), |a, &v| a.min(v));
    let hi = vertices
        .iter()
        .fold(DVec3::splat(f64::NEG_INFINITY), |a, &v| a.max(v));
    (lo, hi)
}

/// `polytope` without the planes whose half-space holds every one of `vertices`, the corners of
/// the stone (a convex stone lies in a half-space exactly when its corners do).
///
/// Cutting the stone by such a plane changes nothing, so the stone cut by the rest is the stone
/// cut by all. This is the reference's own reduction, independent of `tool_cull::needed_planes`:
/// the arrangement walk costs about the fourth power of the plane count and refuses (resource
/// limit) past about 325 planes, which a 320-plane ball polytope with the stone's planes exceeds.
/// A plane is kept unless `n . v <= m` for every corner, so rounding can only keep a plane.
fn reference_without_redundant_planes(
    polytope: &[(DVec3, f64)],
    vertices: &[DVec3],
) -> Vec<(DVec3, f64)> {
    polytope
        .iter()
        .copied()
        .filter(|&(normal, offset)| vertices.iter().any(|&v| normal.dot(v) > offset))
        .collect()
}

/// The mesh of the stone `planes` (with corners `vertices`) cut by every one of `polytopes`,
/// when it closes.
fn reference_clipped(
    planes: &[(DVec3, f64)],
    vertices: &[DVec3],
    polytopes: &[&[(DVec3, f64)]],
) -> Option<SolidMesh> {
    let mut all = planes.to_vec();
    for polytope in polytopes {
        all.extend(reference_without_redundant_planes(polytope, vertices));
    }
    match build_solid_mesh(&all) {
        SolidStatus::Closed(mesh) => Some(mesh),
        _ => None,
    }
}

/// The reference: full plane lists, a bounding-sphere pair pre-test, and no `ToolEnclosed`.
fn reference_warnings(
    planes: &[(DVec3, f64)],
    preform_len: usize,
    tools: &[ToolPrimitive],
    placements: &[(usize, usize)],
    min_facet_area_fraction_of_w2: f64,
) -> Vec<ManufacturabilityWarning> {
    let mut warnings = Vec::new();
    let Some((metrics, vertices)) = measure_solid_with_vertices(planes) else {
        return warnings;
    };
    if tools.is_empty() {
        return warnings;
    }
    let area_threshold = min_facet_area_fraction_of_w2 * metrics.width_axis * metrics.width_axis;
    let min_removed = REMOVED_VOLUME_FRACTION * metrics.volume;
    let eps = VERTEX_EPS * (1.0 + metrics.width_axis);
    let (lo, hi) = reference_extents(&vertices);
    let clipped = |polytopes: &[&[(DVec3, f64)]]| reference_clipped(planes, &vertices, polytopes);

    let shrunk = match build_solid_mesh_geom(planes, tools) {
        SolidStatus::Closed(carved) => Some(shrunk_extremes(
            lo,
            hi,
            &carved,
            EXTENT_FRACTION * (hi - lo).max_element(),
        )),
        _ => None,
    };

    let polytopes: Vec<Vec<(DVec3, f64)>> = tools
        .iter()
        .map(|tool| tessellate_tool(tool, TOOL_SEGMENTS))
        .collect();
    for (k, polytope) in polytopes.iter().enumerate() {
        let (tier, placement) = placements[k];
        let removed = if polytope.is_empty() {
            None
        } else {
            clipped(&[polytope]).filter(|mesh| mesh_volume(mesh) > min_removed)
        };
        let Some(removed) = removed else {
            warnings.push(ManufacturabilityWarning::ToolMissesStone { tier, placement });
            continue;
        };

        let touched: Vec<usize> = facet_areas(&removed)
            .into_iter()
            .filter(|&(id, area)| id < planes.len() && area >= area_threshold)
            .map(|(id, _)| id)
            .collect();
        let stroke_axis = (tools[k].sweep_kind != 0).then(|| tool_axis_f64(&tools[k]));
        if let Some(facet) = broken_through_facet(planes, &touched, stroke_axis) {
            warnings.push(ManufacturabilityWarning::ToolBreaksThrough {
                tier,
                placement,
                facet,
            });
        }

        let mut removes_hull_vertex = false;
        let lost = shrunk.unwrap_or_else(|| flat_extremes_lost(&vertices, polytope, (lo, hi), eps));
        for (vertex, &v) in vertices.iter().enumerate() {
            if !polytope.iter().all(|&(n, m)| n.dot(v) - m < -eps) {
                continue;
            }
            let meeting = planes[preform_len.min(planes.len())..]
                .iter()
                .filter(|&&(n, m)| (n.dot(v) - m).abs() <= eps)
                .count();
            if meeting >= 3 {
                warnings.push(ManufacturabilityWarning::ToolRemovesMeet {
                    tier,
                    placement,
                    vertex,
                });
            }
            removes_hull_vertex |= (0..3).any(|axis| {
                let (low_side, high_side) = lost[axis].into();
                (low_side && (v[axis] - lo[axis]).abs() <= eps)
                    || (high_side && (v[axis] - hi[axis]).abs() <= eps)
            });
        }
        if removes_hull_vertex {
            warnings.push(ManufacturabilityWarning::ToolRemovesHullVertex { tier, placement });
        }
    }

    let spheres: Vec<(DVec3, f64)> = tools.iter().map(reference_bounding_sphere).collect();
    let coarse: Vec<Vec<(DVec3, f64)>> = tools
        .iter()
        .map(|tool| tessellate_tool(tool, OVERLAP_SEGMENTS))
        .collect();
    for a in 0..tools.len() {
        for b in a + 1..tools.len() {
            let ((ca, ra), (cb, rb)) = (spheres[a], spheres[b]);
            if coarse[a].is_empty() || coarse[b].is_empty() || ca.distance(cb) > ra + rb {
                continue;
            }
            if clipped(&[&coarse[a], &coarse[b]])
                .is_some_and(|mesh| mesh_volume(&mesh) > min_removed)
            {
                warnings.push(ManufacturabilityWarning::ToolsOverlap { a, b });
            }
        }
    }
    warnings.extend(sliver_warnings(planes, tools, area_threshold));
    warnings
}

/// `|x|, |y|, |z| <= 1`, in the order x, -x, y, -y, z, -z.
fn unit_cube() -> Vec<(DVec3, f64)> {
    vec![
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 1.0),
        (DVec3::NEG_Y, 1.0),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ]
}

/// The pruned check's warnings, without `ToolEnclosed`.
fn pruned_without_enclosed(
    planes: &[(DVec3, f64)],
    preform_len: usize,
    tools: &[ToolPrimitive],
    placements: &[(usize, usize)],
) -> Vec<ManufacturabilityWarning> {
    concave_tool_warnings(
        planes,
        preform_len,
        tools,
        placements,
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    )
    .into_iter()
    .filter(|warning| !matches!(warning, ManufacturabilityWarning::ToolEnclosed { .. }))
    .collect()
}

fn placements_of(count: usize) -> Vec<(usize, usize)> {
    (0..count).map(|k| (k / 4, k % 4)).collect()
}

/// A scenario per kind of warning (and some that raise none), each a tool list on the unit cube.
fn hand_made_stones() -> Vec<(&'static str, Vec<ToolPrimitive>)> {
    let across = Vec3::X;
    vec![
        (
            "ball outside",
            vec![ToolPrimitive::ball(Vec3::new(5.0, 0.0, 0.0), 0.5)],
        ),
        (
            "ball on a facet",
            vec![ToolPrimitive::ball(Vec3::new(0.0, 0.0, 1.0), 0.4)],
        ),
        (
            "ball on the corner",
            vec![ToolPrimitive::ball(Vec3::new(1.0, 1.0, 1.0), 0.5)],
        ),
        (
            "through hole",
            vec![ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 0.3, 2.0)],
        ),
        (
            "reciprocating groove on a side",
            vec![
                ToolPrimitive::cylinder(Vec3::new(0.0, 1.0, 0.0), Vec3::X, 0.25, 0.5).with_sweep(
                    ToolSweep::AlongAxis,
                    0.4,
                    Vec3::ZERO,
                ),
            ],
        ),
        (
            "across sweep",
            vec![
                ToolPrimitive::cylinder(Vec3::new(0.0, 0.0, 1.0), Vec3::Z, 0.2, 0.3).with_sweep(
                    ToolSweep::AcrossAxis,
                    0.5,
                    across,
                ),
            ],
        ),
        (
            "cone and bicone",
            vec![
                ToolPrimitive::frustum(Vec3::new(0.0, 0.8, 0.0), Vec3::Y, 0.4, 0.1, 0.5),
                ToolPrimitive::bicone(Vec3::new(0.9, 0.0, 0.0), Vec3::X, 0.5, 0.6),
            ],
        ),
        (
            "two balls at one spot",
            vec![
                ToolPrimitive::ball(Vec3::ZERO, 0.3),
                ToolPrimitive::ball(Vec3::ZERO, 0.3),
            ],
        ),
        (
            "two balls that just overlap",
            vec![
                ToolPrimitive::ball(Vec3::new(-0.2, 0.0, 1.0), 0.3),
                ToolPrimitive::ball(Vec3::new(0.2, 0.0, 1.0), 0.3),
            ],
        ),
        (
            "two balls that miss each other",
            vec![
                ToolPrimitive::ball(Vec3::new(-0.6, 0.0, 1.0), 0.2),
                ToolPrimitive::ball(Vec3::new(0.6, 0.0, 1.0), 0.2),
            ],
        ),
        (
            "a ring of grooves",
            (0..8)
                .map(|k| {
                    let angle = std::f32::consts::TAU * k as f32 / 8.0;
                    let dir = Vec3::new(angle.cos(), angle.sin(), 0.0);
                    ToolPrimitive::cylinder(dir * 0.9, Vec3::Z, 0.12, 0.6).with_sweep(
                        ToolSweep::AlongAxis,
                        0.3,
                        Vec3::ZERO,
                    )
                })
                .collect(),
        ),
    ]
}

/// This proves only that pruning changes nothing against the unpruned reference; that a
/// warning is right is pinned by the hand-stated expectations in `manufacturability/tests.rs`
/// and in the enclosed-tool tests of this file.
#[test]
fn the_pruned_check_gives_the_reference_warnings_on_hand_made_stones() {
    let planes = unit_cube();
    for (label, tools) in hand_made_stones() {
        let placements = placements_of(tools.len());
        let reference = reference_warnings(
            &planes,
            0,
            &tools,
            &placements,
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        );
        assert_eq!(
            pruned_without_enclosed(&planes, 0, &tools, &placements),
            reference,
            "{label}"
        );
    }
}

#[test]
fn the_pruned_check_gives_the_reference_warnings_on_the_concave_fixture_and_its_variants() {
    let base = Design::concave_fixture();
    let mut variants = vec![("fixture", base.clone())];
    let mut wider = base.clone();
    wider.concave_tiers[0].diameter_ratio = 0.9;
    variants.push(("wide grooves", wider));
    let mut deep = base.clone();
    deep.concave_tiers[1].displacement[2] = 0.3;
    deep.concave_tiers[1].diameter_ratio = 0.5;
    variants.push(("deep large dimples", deep));
    let mut outside = base;
    outside.concave_tiers[1].displacement = [3.0, 0.0, 0.0];
    variants.push(("dimples far off", outside));
    for (label, design) in variants {
        let solved = design.solve().expect("the fixture solves");
        let (planes, tools, placements) = design
            .geometry_from_solved(&solved)
            .expect("the tiers resolve");
        let preform_len = design.preform.planes().len();
        let reference = reference_warnings(
            &planes,
            preform_len,
            &tools,
            &placements,
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        );
        assert_eq!(
            pruned_without_enclosed(&planes, preform_len, &tools, &placements),
            reference,
            "{label}"
        );
        // Deterministic: the same inputs give the same list, in the same order.
        assert_eq!(
            concave_tool_warnings(
                &planes,
                preform_len,
                &tools,
                &placements,
                DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2
            ),
            concave_tool_warnings(
                &planes,
                preform_len,
                &tools,
                &placements,
                DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2
            ),
            "{label}"
        );
    }
}

/// Concave reference: dropping the polytope planes whose half-space
/// holds every corner of the stone leaves the removed volume unchanged, and keeps the reference
/// inside the arrangement's work limit for the 320-plane ball polytopes of the fixture's
/// dimples, which the unreduced reference refused with a resource limit.
#[test]
fn the_reference_drops_only_planes_that_cannot_touch_the_stone() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture solves");
    let (planes, tools, _) = design
        .geometry_from_solved(&solved)
        .expect("the tiers resolve");
    let (_, vertices) = measure_solid_with_vertices(&planes).expect("the stone measures");
    for (k, tool) in tools.iter().enumerate() {
        let polytope = tessellate_tool(tool, TOOL_SEGMENTS);
        let reduced = reference_without_redundant_planes(&polytope, &vertices);
        assert!(reduced.len() <= polytope.len(), "tool {k}");
        for &(normal, offset) in &polytope {
            if !reduced.contains(&(normal, offset)) {
                assert!(
                    vertices.iter().all(|&v| normal.dot(v) <= offset),
                    "tool {k}: a plane that cuts the stone was dropped"
                );
            }
        }
        let with_all = {
            let mut all = planes.clone();
            all.extend_from_slice(&polytope);
            all
        };
        let reduced_mesh = reference_clipped(&planes, &vertices, &[&polytope]);
        let reduced_mesh =
            reduced_mesh.unwrap_or_else(|| panic!("tool {k}: the reduced reference closes"));
        if polytope.len() < 100 {
            // Small enough for the unreduced arrangement: the same removed volume.
            let SolidStatus::Closed(full) = build_solid_mesh(&with_all) else {
                panic!("tool {k}: the unreduced reference closes");
            };
            let (a, b) = (mesh_volume(&full), mesh_volume(&reduced_mesh));
            assert!(
                (a - b).abs() <= 1e-9 * a.abs().max(1e-12),
                "tool {k}: {a} against {b}"
            );
        }
    }
}

/// A tool that removes volume but never reaches a flat facet is an internal void. This
/// expected warning is stated by hand (an independent expectation, not the reference mirror).
#[test]
fn a_tool_wholly_inside_the_stone_warns_it_is_enclosed() {
    let planes = unit_cube();
    for tool in [
        ToolPrimitive::ball(Vec3::new(0.1, 0.0, 0.2), 0.3),
        ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Y, 0.2, 0.4),
        ToolPrimitive::cylinder(Vec3::ZERO, Vec3::X, 0.2, 0.3).with_sweep(
            ToolSweep::AlongAxis,
            0.3,
            Vec3::ZERO,
        ),
    ] {
        let warnings = concave_tool_warnings(
            &planes,
            0,
            &[tool],
            &[(1, 2)],
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        );
        assert_eq!(
            warnings,
            vec![ManufacturabilityWarning::ToolEnclosed {
                tier: 1,
                placement: 2
            }],
            "{tool:?}"
        );
        assert_eq!(warnings[0].concave_tier(), Some(1));
        let text = warnings[0].to_string();
        assert!(
            text.contains("concave tier 2 placement 3") && text.contains("inside the stone"),
            "{text}"
        );
    }
    // The same ball grown until it reaches the +z facet is a plain cut, not a void.
    let reaching = ToolPrimitive::ball(Vec3::new(0.1, 0.0, 0.8), 0.3);
    let warnings = concave_tool_warnings(
        &planes,
        0,
        &[reaching],
        &[(0, 0)],
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    assert!(
        !warnings
            .iter()
            .any(|w| matches!(w, ManufacturabilityWarning::ToolEnclosed { .. })),
        "{warnings:?}"
    );
}

/// The `[X, Y, Z]` displacement that puts concave tier `tier`'s first tool at `target`.
///
/// It inverts `tool_centre` (`c0 + W * (X u + Y v - Z n)`) with the very frame and contact
/// point the resolver uses.
fn displacement_to(design: &Design, solved: &[SolvedTier], tier: usize, target: DVec3) -> [f64; 3] {
    let (metrics, vertices) = measure_solid_with_vertices(&design.planes_from_solved(solved))
        .expect("the fixture closes");
    let concave = &design.concave_tiers[tier];
    let frame = dop_frame(
        concave.angle_deg,
        concave.indices[0],
        design.meta.gear_index_offset,
        design.meta.gear_teeth,
    );
    let (u, v, n) = frame;
    let contact = support_vertex_in(design.concave_frame, &vertices, frame, metrics.width_axis)
        .expect("the stone has corners");
    let offset = (target - contact) / metrics.width_axis;
    [offset.dot(u), offset.dot(v), -offset.dot(n)]
}

/// An enclosed dimple is reported against its tier, once per placement, through the design API.
/// A dimple another tool reaches is not enclosed: it opens into that tool, and the check
/// reports the overlap instead. On the fixture one Groove tool reaches one of the four dimples.
///
/// The position is computed, not scanned. A dop-frame tool starts at the stone's contact point
/// for its facet normal and moves along `-n`. On the fixture that contact point is a
/// knife-edge girdle corner, where `-n` points out through the pavilion facet: the ball's
/// centre is outside the stone at every depth from `0.04` to `0.6`, so `Z` alone cannot give
/// an enclosed dimple. `X` and `Y` carry the tool into the body, and `displacement_to` solves
/// for them.
#[test]
fn an_enclosed_concave_tier_is_reported_by_the_design_check() {
    let fixture = Design::concave_fixture();
    let solved = fixture.solve().expect("the fixture solves");
    assert!(
        !check_concave_tools(&fixture, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2)
            .iter()
            .any(|w| matches!(w, ManufacturabilityWarning::ToolEnclosed { .. })),
        "the fixture's own tools all cut the surface"
    );

    // Inside the stone, which spans +-0.877 in x and z and -0.70 .. 0.52 in y (mast units),
    // a third of the way out from its axis at mid-height.
    let mut design = fixture;
    design.concave_tiers[1].displacement =
        displacement_to(&design, &solved, 1, DVec3::new(0.3, -0.05, 0.0));

    // The premise: every dimple ball clears every facet by well over its own radius.
    let (planes, tools, placements) = design
        .geometry_from_solved(&solved)
        .expect("the tiers resolve");
    let dimples: Vec<_> = tools
        .iter()
        .zip(&placements)
        .filter(|&(_, &(tier, _))| tier == 1)
        .collect();
    assert_eq!(dimples.len(), 4, "one ball per dimple placement");
    let all_warnings = check_concave_tools(&design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2);
    println!("{}", warnings_report(&all_warnings, &tools, &placements));
    for (tool, &(_, placement)) in dimples {
        let centre = DVec3::new(
            f64::from(tool.origin[0]),
            f64::from(tool.origin[1]),
            f64::from(tool.origin[2]),
        );
        let radius = f64::from(tool.origin[3]);
        let clearance = planes
            .iter()
            .map(|&(normal, offset)| (offset - normal.dot(centre)) / normal.length())
            .fold(f64::INFINITY, f64::min);
        println!(
            "dimple placement {placement}: centre {centre:.9?} radius {radius:.9} clearance {clearance:.9}\n{}",
            enclosed_probe(&planes, tool)
        );
        assert!(
            clearance > 2.0 * radius,
            "placement {placement}: the ball (radius {radius}) at {centre:?} is only {clearance} \
             inside the nearest facet, so the fixture does not enclose it"
        );
    }

    let enclosed: Vec<_> = all_warnings
        .iter()
        .filter(|w| matches!(w, ManufacturabilityWarning::ToolEnclosed { .. }))
        .cloned()
        .collect();
    // Whether another tool reaches the dimple at `placement`: an overlap names its tool.
    let opened = |placement: usize| {
        let tool = placements
            .iter()
            .position(|&entry| entry == (1, placement))
            .expect("the dimple tier has this placement");
        all_warnings.iter().any(|warning| {
            matches!(
                warning,
                ManufacturabilityWarning::ToolsOverlap { a, b } if *a == tool || *b == tool
            )
        })
    };
    let expected: Vec<_> = (0..4)
        .filter(|&placement| !opened(placement))
        .map(|placement| ManufacturabilityWarning::ToolEnclosed { tier: 1, placement })
        .collect();
    assert!(
        !expected.is_empty(),
        "the fixture leaves no dimple that no other tool reaches"
    );
    assert_eq!(
        enclosed, expected,
        "one per dimple placement no other tool reaches, none for the grooves"
    );
}

/// Every warning of the design check, one per line with `{:?}`, and the tool index each
/// `(tier, placement)` has, so a `ToolsOverlap { a, b }` can be read against the placements.
fn warnings_report(
    warnings: &[ManufacturabilityWarning],
    tools: &[ToolPrimitive],
    placements: &[(usize, usize)],
) -> String {
    let mut text = format!("{} warning(s) from check_concave_tools:\n", warnings.len());
    for warning in warnings {
        let _ = writeln!(text, "  {warning:?}");
    }
    for (k, (tool, &(tier, placement))) in tools.iter().zip(placements).enumerate() {
        let _ = writeln!(
            text,
            "  tool {k} is tier {tier} placement {placement}, kind {} origin {:.9?}",
            tool.kind, tool.origin
        );
    }
    let missing = placements
        .iter()
        .position(|&placement| placement == (1, 3))
        .map(|k| {
            let missed = warnings.contains(&ManufacturabilityWarning::ToolMissesStone {
                tier: 1,
                placement: 3,
            });
            let named_by_overlap = warnings.iter().any(|w| {
                matches!(w, ManufacturabilityWarning::ToolsOverlap { a, b } if *a == k || *b == k)
            });
            format!("placement 3 is tool {k}: reported as missing {missed}, named by an overlap {named_by_overlap}")
        });
    let _ = writeln!(text, "  {missing:?}");
    text
}

/// What `concave_tool_warnings_with_flat` measures for `tool` on the stone `planes`: whether
/// its box lies outside the stone, the clipped mesh's volume against the floor, and the area
/// of every flat facet the tool touches against the contact floor.
fn enclosed_probe(planes: &[(DVec3, f64)], tool: &ToolPrimitive) -> String {
    let Some((metrics, vertices)) = measure_solid_with_vertices(planes) else {
        return "    the flat stone does not measure\n".to_owned();
    };
    let eps = VERTEX_EPS * (1.0 + metrics.width_axis);
    let min_removed = REMOVED_VOLUME_FRACTION * metrics.volume;
    let contact_floor = CONTACT_AREA_FRACTION * metrics.width_axis * metrics.width_axis;
    let never = || false;
    let solids = Solids {
        probe: build_solid_mesh,
        stopped: &never,
    };
    let stone = stone_around(planes, &vertices, eps, solids);
    let polytope = tessellate_tool(tool, TOOL_SEGMENTS);
    let bounds = tool_bounds(tool, TOOL_SEGMENTS);
    let outside = bounds
        .as_ref()
        .map(|b| outside_stone(&Bound::Obb(b), planes, eps));
    let mut text = format!(
        "    polytope planes {}, bounds {}, outside the stone {outside:?}\n",
        polytope.len(),
        bounds.is_some()
    );
    let clipped = bounds.as_ref().map_or(Ok(None), |bounds| {
        stone.clipped(&[(polytope.as_slice(), bounds)])
    });
    let (mesh, kept) = match clipped {
        Ok(Some(completed)) => completed,
        Ok(None) => {
            text.push_str("    the clipped mesh does not close\n");
            return text;
        }
        Err(end) => {
            let _ = writeln!(text, "    clipped reconstruction did not finish ({end:?})");
            return text;
        }
    };
    let _ = writeln!(
        text,
        "    removed volume {:.12e} (floor {min_removed:.12e}), contact floor {contact_floor:.12e}, \
         flat planes kept {}",
        mesh_volume(&mesh),
        kept.len()
    );
    for (id, area) in facet_areas(&mesh) {
        if id < kept.len() {
            let _ = writeln!(
                text,
                "    flat facet {id} (stone plane {}): area {area:.12e}",
                kept[id]
            );
        }
    }
    text
}

/// A hash collision must not hand one stone another's warnings: a cache hit needs every
/// input equal, not only the 64-bit hash.
#[test]
fn a_cache_hit_needs_every_input_to_match_not_only_the_hash() {
    let threshold = DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2;
    let key = ConcaveWarningsKey::new(&unit_cube(), 0, &[], &[], threshold);
    let stored = vec![ManufacturabilityWarning::ToolMissesStone {
        tier: 0,
        placement: 0,
    }];
    let cache = vec![(key.clone(), stored.clone())];
    assert_eq!(cached_concave_warnings(&cache, &key), Some(stored));

    // Another stone under the same hash. A real 64-bit collision cannot be searched for, so
    // the key is forged: same hash, one input bit different.
    let mut collider = key.clone();
    collider.inputs[4] ^= 1;
    assert_eq!(collider.hash, key.hash);
    assert_eq!(cached_concave_warnings(&cache, &collider), None);
}

/// Every input the warnings read is in the key, so a change to any of them is a miss.
#[test]
fn the_cache_key_sees_every_input() {
    let threshold = DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2;
    let ball = |radius: f32| ToolPrimitive::ball(Vec3::new(0.0, 0.5, 0.0), radius);
    let base = ConcaveWarningsKey::new(&unit_cube(), 0, &[ball(0.1)], &[(0, 0)], threshold);
    assert_eq!(
        base,
        ConcaveWarningsKey::new(&unit_cube(), 0, &[ball(0.1)], &[(0, 0)], threshold),
        "the same inputs give the same key"
    );
    let mut moved = unit_cube();
    moved[0].1 = 1.5;
    let others = [
        ConcaveWarningsKey::new(&moved, 0, &[ball(0.1)], &[(0, 0)], threshold),
        ConcaveWarningsKey::new(&unit_cube(), 1, &[ball(0.1)], &[(0, 0)], threshold),
        ConcaveWarningsKey::new(&unit_cube(), 0, &[ball(0.2)], &[(0, 0)], threshold),
        ConcaveWarningsKey::new(&unit_cube(), 0, &[], &[], threshold),
        ConcaveWarningsKey::new(&unit_cube(), 0, &[ball(0.1)], &[(0, 1)], threshold),
        ConcaveWarningsKey::new(&unit_cube(), 0, &[ball(0.1)], &[(0, 0)], 2.0 * threshold),
    ];
    for (position, other) in others.iter().enumerate() {
        assert_ne!(*other, base, "input {position} is not in the key");
    }
}

/// A stone asked about from another thread gives the same answer (the cache is shared and
/// must never change a result).
#[test]
fn the_warnings_are_the_same_on_another_thread() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture solves");
    let here = check_concave_tools(&design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2);
    let there = std::thread::scope(|scope| {
        scope
            .spawn(|| check_concave_tools(&design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2))
            .join()
            .expect("the check does not panic")
    });
    assert_eq!(here, there);
}
