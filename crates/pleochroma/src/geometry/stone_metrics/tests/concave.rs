//! [`build_solid_mesh_geom`] coverage: the planar path is untouched, and
//! tool-carved meshes have the right volume, are closed, wind outward and
//! draw only facet boundaries.

pub(super) const SOURCE: &str = file!();

use std::f64::consts::{PI, TAU};

use glam::{DVec3, Vec3};

use super::super::concave::polytope_volume;
use crate::geometry::{
    stone_metrics::{
        SolidMesh, SolidStatus, TOOL_SEGMENTS, build_solid_mesh, build_solid_mesh_geom,
        mesh_volume, tessellate_tool,
    },
    tool::ToolPrimitive,
};

/// Axis-aligned box `|x| <= hx, |y| <= hy, |z| <= hz`. The half-extents used
/// below are multiples of `2^-1`, so they sit exactly on the snap grid.
fn slab(hx: f64, hy: f64, hz: f64) -> Vec<(DVec3, f64)> {
    vec![
        (DVec3::X, hx),
        (DVec3::NEG_X, hx),
        (DVec3::Y, hy),
        (DVec3::NEG_Y, hy),
        (DVec3::Z, hz),
        (DVec3::NEG_Z, hz),
    ]
}

fn carve(planes: &[(DVec3, f64)], tools: &[ToolPrimitive]) -> SolidMesh {
    match build_solid_mesh_geom(planes, tools) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("expected a closed concave mesh, got {other:?}"),
    }
}

fn bits(v: DVec3) -> [u64; 3] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
}

fn assert_bit_identical(a: &SolidMesh, b: &SolidMesh, label: &str) {
    let vs = |m: &SolidMesh| m.positions.iter().copied().map(bits).collect::<Vec<_>>();
    let ns = |m: &SolidMesh| m.normals.iter().copied().map(bits).collect::<Vec<_>>();
    let rs = |m: &SolidMesh| {
        m.rings
            .iter()
            .map(|(f, r)| (*f, r.iter().copied().map(bits).collect::<Vec<_>>()))
            .collect::<Vec<_>>()
    };
    assert_eq!(vs(a), vs(b), "{label}: positions");
    assert_eq!(ns(a), ns(b), "{label}: normals");
    assert_eq!(a.facet_id, b.facet_id, "{label}: facet ids");
    assert_eq!(a.indices, b.indices, "{label}: indices");
    assert_eq!(rs(a), rs(b), "{label}: rings");
    assert!(
        b.piece_normals.is_none() && b.edge_visible.is_none(),
        "{label}: the planar path must leave the concave fields empty"
    );
}

#[test]
fn build_solid_mesh_geom_with_no_tools_equals_build_solid_mesh() {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let fixtures = [
        ("plain box", slab(1.0, 0.6, 1.0)),
        (
            "hip-roofed block",
            vec![
                (DVec3::X, 1.0),
                (DVec3::NEG_X, 1.0),
                (DVec3::Z, 1.0),
                (DVec3::NEG_Z, 1.0),
                (DVec3::NEG_Y, 0.5),
                (DVec3::new(s, s, 0.0), s),
                (DVec3::new(-s, s, 0.0), s),
                (DVec3::new(0.0, s, s), s),
                (DVec3::new(0.0, s, -s), s),
            ],
        ),
    ];
    for (label, planes) in &fixtures {
        let (SolidStatus::Closed(want), SolidStatus::Closed(got)) =
            (build_solid_mesh(planes), build_solid_mesh_geom(planes, &[]))
        else {
            panic!("{label}: fixture must close");
        };
        assert_bit_identical(&want, &got, label);
    }
}

#[test]
fn tessellated_cylinder_groove_through_slab_matches_closed_form() {
    let planes = slab(2.0, 0.5, 2.0);
    // Axis along the slab's thickness, ends well outside it.
    let tool = ToolPrimitive::cylinder(Vec3::new(0.3, 0.0, 0.2), Vec3::Y, 0.7, 1.0);
    let mesh = carve(&planes, &[tool]);
    let r = f64::from(0.7_f32);
    let want = (PI * r).mul_add(-r, 16.0);
    let got = mesh_volume(&mesh);
    assert!(
        ((got - want) / want).abs() < 1e-9,
        "volume {got} vs closed form {want}"
    );
}

/// Area of the part of a disc of radius `rho` beyond a chord at distance `d`
/// from its centre.
fn circular_segment_area(rho: f64, d: f64) -> f64 {
    d.mul_add(
        -d.mul_add(-d, rho * rho).sqrt(),
        rho * rho * (d / rho).acos(),
    )
}

#[test]
fn tessellated_partial_cylinder_groove_is_within_polygon_bound() {
    let planes = slab(2.0, 1.0, 0.5);
    let r = 0.5_f64;
    // Axis centre 0.4 r above the top face: the groove is 0.6 r deep.
    let cy = f32::from(1u8) + 0.2;
    let tool = ToolPrimitive::cylinder(Vec3::new(0.0, cy, 0.0), Vec3::Z, 0.5, 1.0);
    let mesh = carve(&planes, &[tool]);
    let got = mesh_volume(&mesh);

    let n = TOOL_SEGMENTS as f64;
    let circum = (TAU / (n * (TAU / n).sin())).sqrt();
    let apothem = circum * (PI / n).cos();
    let delta = f64::from(cy) - 1.0;
    // The polygon contains the circle of its apothem and lies inside the
    // circle of its circumradius, so the removed area (times the 1.0 thick
    // slab) is bracketed by the two circular segments.
    let lo = circular_segment_area(apothem * r, delta);
    let hi = circular_segment_area(circum * r, delta);
    let full = 4.0 * 2.0 * 1.0;
    let slack = 1e-9 * full;
    assert!(
        full - hi - slack <= got && got <= full - lo + slack,
        "volume {got} outside [{}, {}]",
        full - hi,
        full - lo
    );
    // And the bracket is tight: it bounds the true groove to well under 1 %.
    let exact = circular_segment_area(r, delta);
    assert!((hi - lo) / exact < 0.01, "bracket {lo}..{hi} vs {exact}");
}

#[test]
fn cube_minus_interior_ball_matches_icosphere_volume_constant() {
    let planes = slab(1.0, 1.0, 1.0);
    let tool = ToolPrimitive::ball(Vec3::new(0.1, -0.05, 0.2), 0.5);
    let constant = polytope_volume(&tool, TOOL_SEGMENTS);
    let sphere = 4.0 * PI * 0.5_f64.powi(3) / 3.0;
    assert!(
        ((constant - sphere) / sphere).abs() < 0.01,
        "constant {constant} vs sphere {sphere}"
    );
    let got = mesh_volume(&carve(&planes, &[tool]));
    assert!(
        ((got - (8.0 - constant)) / constant).abs() < 1e-9,
        "volume {got} vs {}",
        8.0 - constant
    );
}

/// A slab with a through groove, two overlapping dimples and a swept tool: the
/// fixture for the closure, winding and order tests.
fn busy_fixture() -> (Vec<(DVec3, f64)>, Vec<ToolPrimitive>) {
    let tools =
        vec![
            ToolPrimitive::cylinder(Vec3::new(-0.8, 0.0, 0.1), Vec3::Y, 0.5, 1.5),
            ToolPrimitive::ball(Vec3::new(2.0, 0.2, 0.1), 0.6),
            ToolPrimitive::ball(Vec3::new(1.7, 0.4, 0.3), 0.5),
            ToolPrimitive::frustum(Vec3::new(0.4, -1.0, -0.4), Vec3::Y, 0.15, 0.45, 0.3)
                .with_sweep(crate::geometry::tool::ToolSweep::AlongAxis, 0.1, Vec3::X),
        ];
    (slab(2.0, 1.0, 1.0), tools)
}

/// Every directed edge must have a reversed twin once edges are split at the
/// mesh vertices lying on them (the decomposition's T-junctions), matching
/// endpoints within `tol`. This is the closedness the divergence volume needs.
fn assert_closed(mesh: &SolidMesh, tol: f64) {
    let mut corners: Vec<DVec3> = mesh
        .rings
        .iter()
        .flat_map(|(_, r)| r.iter().copied())
        .collect();
    corners.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut edges: Vec<(DVec3, DVec3)> = Vec::new();
    for (_, ring) in &mesh.rings {
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            let ab = b - a;
            let len2 = ab.length_squared();
            if len2 < tol * tol {
                continue;
            }
            let lo = corners.partition_point(|c| c.x < a.x.min(b.x) - tol);
            let hi = corners.partition_point(|c| c.x <= a.x.max(b.x) + tol);
            let mut cuts: Vec<(f64, DVec3)> = vec![(0.0, a), (1.0, b)];
            for &p in &corners[lo..hi] {
                let t = (p - a).dot(ab) / len2;
                if t > 0.0 && t < 1.0 && (p - (a + ab * t)).length() <= tol {
                    cuts.push((t, p));
                }
            }
            cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
            for w in cuts.windows(2) {
                if (w[1].1 - w[0].1).length() > tol {
                    edges.push((w[0].1, w[1].1));
                }
            }
        }
    }
    let mut order: Vec<usize> = (0..edges.len()).collect();
    order.sort_by(|&i, &j| edges[i].0.x.total_cmp(&edges[j].0.x));
    let starts: Vec<f64> = order.iter().map(|&i| edges[i].0.x).collect();
    let mut used = vec![false; edges.len()];
    for i in 0..edges.len() {
        if used[i] {
            continue;
        }
        let (a, b) = edges[i];
        let lo = starts.partition_point(|&x| x < b.x - tol);
        let hi = starts.partition_point(|&x| x <= b.x + tol);
        let twin = order[lo..hi].iter().copied().find(|&j| {
            j != i
                && !used[j]
                && (edges[j].0 - b).length() <= tol
                && (edges[j].1 - a).length() <= tol
        });
        let Some(j) = twin else {
            panic!("edge {a:?} -> {b:?} has no reversed twin: the mesh is open");
        };
        used[i] = true;
        used[j] = true;
    }
}

#[test]
fn concave_mesh_is_closed() {
    let (planes, tools) = busy_fixture();
    let mesh = carve(&planes, &tools);
    let width = 4.0;
    assert_closed(&mesh, 5e-9 * width);
    // Independent of edge matching: a closed surface has zero total vector area.
    let mut flux = DVec3::ZERO;
    for (_, ring) in &mesh.rings {
        for w in ring[1..].windows(2) {
            flux += 0.5 * (w[0] - ring[0]).cross(w[1] - ring[0]);
        }
    }
    assert!(
        flux.length() < 1e-9 * width * width,
        "net area vector {flux:?}"
    );
}

#[test]
fn concave_mesh_volume_is_independent_of_tool_order() {
    let planes = slab(1.5, 1.5, 1.5);
    let t1 = ToolPrimitive::ball(Vec3::new(0.3, 0.0, 0.0), 0.6);
    let t2 = ToolPrimitive::ball(Vec3::new(-0.2, 0.1, 0.1), 0.6);
    let t3 = ToolPrimitive::cylinder(Vec3::new(0.1, 0.2, 0.0), Vec3::Z, 0.4, 2.0);
    let base = mesh_volume(&carve(&planes, &[t1, t2, t3]));
    for order in [[t3, t2, t1], [t2, t3, t1], [t3, t1, t2]] {
        let v = mesh_volume(&carve(&planes, &order));
        assert!(
            ((v - base) / base).abs() < 1e-9,
            "volume {v} differs from {base}"
        );
    }
}

#[test]
fn concave_mesh_piece_windings_point_out_of_the_stone() {
    let (planes, tools) = busy_fixture();
    let mesh = carve(&planes, &tools);
    let normals = mesh
        .piece_normals
        .as_ref()
        .expect("concave path fills normals");
    assert_eq!(normals.len(), mesh.rings.len());
    for (i, (facet, ring)) in mesh.rings.iter().enumerate() {
        let mut area = DVec3::ZERO;
        for w in ring[1..].windows(2) {
            area += (w[0] - ring[0]).cross(w[1] - ring[0]);
        }
        assert!(
            area.dot(normals[i]) > 0.0,
            "ring {i} (facet {facet}) winds against its outward normal"
        );
    }
}

#[test]
fn edge_visibility_hides_tessellation_seams_and_shows_facet_tool_boundaries() {
    let planes = slab(2.0, 0.5, 2.0);
    let tool = ToolPrimitive::cylinder(Vec3::new(0.3, 0.0, 0.2), Vec3::Y, 0.7, 1.0);
    let mesh = carve(&planes, &[tool]);
    let visible = mesh
        .edge_visible
        .as_ref()
        .expect("concave path fills visibility");
    assert_eq!(visible.len(), mesh.rings.len());
    let tool_planes = tessellate_tool(&tool, TOOL_SEGMENTS);
    let eps = 1e-7 * 4.0;
    let on_p = |p: DVec3| {
        planes
            .iter()
            .filter(|&&(n, m)| (n.dot(p) - m).abs() <= eps)
            .count()
    };
    let on_tool = |p: DVec3| {
        let d: Vec<f64> = tool_planes.iter().map(|&(n, m)| n.dot(p) - m).collect();
        d.iter().all(|&x| x <= eps) && d.iter().any(|&x| x.abs() <= eps)
    };
    // [flat hidden, flat visible, tool hidden, tool visible]
    let mut seen = [0usize; 4];
    for (i, (facet, ring)) in mesh.rings.iter().enumerate() {
        assert_eq!(visible[i].len(), ring.len());
        for (j, &vis) in visible[i].iter().enumerate() {
            let mid = 0.5 * (ring[j] + ring[(j + 1) % ring.len()]);
            let is_tool = *facet >= planes.len();
            // A flat piece draws its stone edges and the groove rim; a tool
            // piece draws only where it meets the flat facets.
            let want = if is_tool {
                on_p(mid) >= 1
            } else {
                on_p(mid) >= 2 || on_tool(mid)
            };
            assert_eq!(vis, want, "ring {i} (facet {facet}) edge {j} at {mid:?}");
            seen[usize::from(is_tool) * 2 + usize::from(vis)] += 1;
        }
    }
    assert!(seen.iter().all(|&c| c > 0), "every class occurs: {seen:?}");
}

/// A closed surface has zero total vector area.
fn assert_zero_flux(mesh: &SolidMesh, width: f64) {
    let mut flux = DVec3::ZERO;
    for (_, ring) in &mesh.rings {
        for w in ring[1..].windows(2) {
            flux += 0.5 * (w[0] - ring[0]).cross(w[1] - ring[0]);
        }
    }
    assert!(
        flux.length() < 1e-9 * width * width,
        "net area vector {flux:?}"
    );
}

/// Area of the equal-area polygon a tool of `radius` tessellates to.
fn tool_polygon_area(radius: f32) -> f64 {
    let r = f64::from(radius);
    PI * r * r
}

/// A cylinder whose cap plane is the table plane exactly opens a pocket: the cap is no
/// surface of the carved stone.
#[test]
fn a_tool_cap_flush_with_a_facet_opens_a_pocket() {
    let planes = slab(2.0, 0.5, 2.0);
    // Spans y in [0, 0.5]; the top cap is the plane y = 0.5.
    // The pocket is the tool's whole length, twice the half length, so 0.5 deep.
    let tool = ToolPrimitive::cylinder(Vec3::new(0.3, 0.25, 0.2), Vec3::Y, 0.7, 0.25);
    let mesh = carve(&planes, &[tool]);
    let want = tool_polygon_area(0.7).mul_add(-0.5, 16.0);
    let got = mesh_volume(&mesh);
    assert!(
        ((got - want) / want).abs() < 1e-9,
        "volume {got} vs closed form {want}"
    );
    assert_zero_flux(&mesh, 4.0);
}

/// An exact repeat of a tool adds nothing.
#[test]
fn a_tool_listed_twice_carves_like_one() {
    let planes = slab(2.0, 0.5, 2.0);
    let tool = ToolPrimitive::cylinder(Vec3::new(0.3, 0.0, 0.2), Vec3::Y, 0.7, 0.25);
    let once = mesh_volume(&carve(&planes, &[tool]));
    let twice_mesh = carve(&planes, &[tool, tool]);
    let twice = mesh_volume(&twice_mesh);
    assert!(((twice - once) / once).abs() < 1e-12, "{twice} vs {once}");
    assert_zero_flux(&twice_mesh, 4.0);
}

/// Two cylinders on one axis with the same radius share every side plane: the carved
/// volume is that of their union.
#[test]
fn tools_sharing_side_planes_carve_their_union() {
    let planes = slab(2.0, 0.5, 2.0);
    // Axial ranges [-0.25, 0] and [-0.125, 0.375], overlapping on [-0.125, 0].
    let a = ToolPrimitive::cylinder(Vec3::new(0.3, -0.125, 0.2), Vec3::Y, 0.7, 0.125);
    let b = ToolPrimitive::cylinder(Vec3::new(0.3, 0.125, 0.2), Vec3::Y, 0.7, 0.25);
    let want = tool_polygon_area(0.7).mul_add(-0.625, 16.0);
    for order in [[a, b], [b, a]] {
        let mesh = carve(&planes, &order);
        let got = mesh_volume(&mesh);
        assert!(
            ((got - want) / want).abs() < 1e-9,
            "volume {got} vs closed form {want}"
        );
        assert_zero_flux(&mesh, 4.0);
    }
}

/// Total area of a mesh's face rings.
fn surface_area(mesh: &SolidMesh) -> f64 {
    let mut area = 0.0;
    for (_, ring) in &mesh.rings {
        let mut vector_area = DVec3::ZERO;
        for w in ring[1..].windows(2) {
            vector_area += 0.5 * (w[0] - ring[0]).cross(w[1] - ring[0]);
        }
        area += vector_area.length();
    }
    area
}

/// Two cylinders on one axis whose caps meet in one plane inside the stone share that
/// coplanar cap: it is no surface of the union, so the carved surface (in either list
/// order) has the area of one cylinder spanning both; fails when the shared cap stays a wall.
#[test]
fn tools_sharing_a_coplanar_cap_carve_one_surface() {
    let planes = slab(2.0, 0.5, 2.0);
    let lower = ToolPrimitive::cylinder(Vec3::new(0.3, -0.125, 0.2), Vec3::Y, 0.7, 0.125);
    let upper = ToolPrimitive::cylinder(Vec3::new(0.3, 0.125, 0.2), Vec3::Y, 0.7, 0.125);
    let whole = ToolPrimitive::cylinder(Vec3::new(0.3, 0.0, 0.2), Vec3::Y, 0.7, 0.25);
    let want = surface_area(&carve(&planes, &[whole]));
    for order in [[lower, upper], [upper, lower]] {
        let mesh = carve(&planes, &order);
        let got = surface_area(&mesh);
        assert!(
            ((got - want) / want).abs() < 1e-9,
            "surface area {got} vs the single cylinder's {want}"
        );
        assert_zero_flux(&mesh, 4.0);
    }
}

/// The carved volume of a tool wholly inside a stone is the stone's minus the tool
/// polytope's, for the shapes and sweeps the through-cut tests do not reach; fails when a bicone
/// or an across-axis sweep carves a volume off the polytope's by more than the bound.
#[test]
fn carved_volume_of_a_bicone_and_of_across_axis_sweeps_matches_the_polytope() {
    use crate::geometry::tool::ToolSweep;
    let planes = slab(1.5, 1.5, 1.5);
    let centre = Vec3::new(0.1, -0.05, 0.2);
    let tools = [
        ToolPrimitive::bicone(centre, Vec3::Y, 0.5, 0.4),
        ToolPrimitive::bicone(centre, Vec3::Y, 0.5, 0.4).with_sweep(
            ToolSweep::AlongAxis,
            0.2,
            Vec3::ZERO,
        ),
        ToolPrimitive::cylinder(centre, Vec3::Y, 0.3, 0.4).with_sweep(
            ToolSweep::AcrossAxis,
            0.3,
            Vec3::X,
        ),
        ToolPrimitive::frustum(centre, Vec3::Y, 0.2, 0.4, 0.4).with_sweep(
            ToolSweep::AcrossAxis,
            0.3,
            Vec3::Z,
        ),
        ToolPrimitive::ball(centre, 0.4).with_sweep(ToolSweep::AcrossAxis, 0.3, Vec3::X),
    ];
    for tool in tools {
        let removed = polytope_volume(&tool, TOOL_SEGMENTS);
        assert!(removed > 0.0, "{tool:?}");
        let got = mesh_volume(&carve(&planes, &[tool]));
        assert!(
            ((got - (27.0 - removed)) / removed).abs() < 1e-8,
            "{tool:?}: volume {got} vs {}",
            27.0 - removed
        );
    }
}

/// The volume of `tool` in `f64` from its own numbers (radii, half length, stroke), by closed
/// form and without any geometry code of the crate. The solid is a convex body `K` of volume
/// `V0` (ball: `4/3 pi r^3`; cylinder: `pi r^2 2h`; frustum: `pi 2h (r0^2 + r0 r1 + r1^2) / 3`;
/// bicone: its two frusta from the end radii to the rim, `pi h (a^2 + a b + b^2) / 3` each),
/// swept by the segment `[-s, s]` along a direction `d`: the volume of a Minkowski sum with a
/// segment is `V0 + 2 s A`, with `A` the area of `K` projected along `d`. Along the axis `A`
/// is the disc of the widest radius, `pi rmax^2`; across the axis it is the profile seen from
/// the side: ball `pi r^2`, cylinder `2 r 2h`, frustum `(r0 + r1) 2h`, bicone
/// `h (r0 + 2 rim + r1)`.
fn closed_form_volume(tool: &ToolPrimitive) -> f64 {
    use crate::geometry::tool::{ToolKind, ToolSweep};
    let rim = f64::from(tool.origin[3]);
    let hl = f64::from(tool.axis[3]);
    let (rn, rp) = (f64::from(tool.profile[0]), f64::from(tool.profile[1]));
    let kind = tool.kind().expect("a known kind");
    let frustum_volume = |h: f64, a: f64, b: f64| {
        let (aa, ab, bb) = (a * a, a * b, b * b);
        PI * h * (aa + ab + bb) / 3.0
    };
    let v0 = match kind {
        ToolKind::Ball => 4.0 / 3.0 * PI * rim.powi(3),
        ToolKind::Cylinder => PI * rim * rim * 2.0 * hl,
        ToolKind::Frustum => frustum_volume(2.0 * hl, rn, rp),
        ToolKind::Bicone => frustum_volume(hl, rn, rim) + frustum_volume(hl, rim, rp),
    };
    let sweep = tool.sweep().expect("a known sweep");
    let s = f64::from(tool.profile[2]);
    let widest = match kind {
        ToolKind::Ball | ToolKind::Cylinder | ToolKind::Bicone => rim,
        ToolKind::Frustum => rn.max(rp),
    };
    let side_area = match kind {
        ToolKind::Ball => PI * rim * rim,
        ToolKind::Cylinder => 2.0 * rim * 2.0 * hl,
        ToolKind::Frustum => (rn + rp) * 2.0 * hl,
        ToolKind::Bicone => hl * (2.0f64.mul_add(rim, rn) + rp),
    };
    match sweep {
        ToolSweep::None => v0,
        ToolSweep::AlongAxis => 2.0f64.mul_add(s * PI * widest * widest, v0),
        ToolSweep::AcrossAxis => 2.0f64.mul_add(s * side_area, v0),
    }
}

/// `max - min` of `dir . p` over the vertices of the tool-surface rings (facet id at or past
/// the planes) of `mesh`.
fn tool_extent_along(mesh: &SolidMesh, plane_count: usize, dir: DVec3) -> f64 {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for (_, ring) in mesh.rings.iter().filter(|(facet, _)| *facet >= plane_count) {
        for &vertex in ring {
            lo = lo.min(dir.dot(vertex));
            hi = hi.max(dir.dot(vertex));
        }
    }
    assert!(hi > lo, "the mesh has tool-surface rings");
    hi - lo
}

/// The carved volume of every tool shape and sweep is the cube's minus the tool's closed
/// form (`closed_form_volume`, no crate geometry code), so a bicone tessellated as the wrong
/// shape, a sweep by the wrong stroke or along the wrong direction cannot pass by agreeing
/// with itself. Exact (`1e-6`) for the prisms, cones and bicones, swept along the axis or not;
/// `1 %` for the ball and the across-axis sweeps, which depend on the polygon's width. Each
/// swept tool's surface also spans the unswept extent plus the stroke along the sweep
/// direction and the unswept extent across it.
#[test]
fn carved_volume_of_every_tool_shape_and_sweep_matches_its_closed_form() {
    use crate::geometry::tool::ToolSweep;
    let planes = slab(1.5, 1.5, 1.5);
    let centre = Vec3::new(0.1, -0.05, 0.2);
    let tilted = Vec3::new(0.3, 0.9, 0.4).normalize();
    let along = |t: ToolPrimitive| t.with_sweep(ToolSweep::AlongAxis, 0.2, Vec3::ZERO);
    let across = |t: ToolPrimitive, d: Vec3| t.with_sweep(ToolSweep::AcrossAxis, 0.3, d);
    let cylinder = ToolPrimitive::cylinder(centre, Vec3::Y, 0.3, 0.4);
    let frustum = ToolPrimitive::frustum(centre, Vec3::Y, 0.2, 0.4, 0.4);
    let bicone = ToolPrimitive::bicone(centre, Vec3::Y, 0.5, 0.4);
    let tools = [
        cylinder,
        frustum,
        bicone,
        along(cylinder),
        along(frustum),
        along(bicone),
        across(cylinder, Vec3::X),
        across(cylinder, Vec3::Z),
        across(frustum, Vec3::X),
        across(frustum, Vec3::Z),
        across(ToolPrimitive::ball(centre, 0.4), Vec3::X),
        ToolPrimitive::bicone(centre, tilted, 0.5, 0.4),
    ];
    for tool in tools {
        assert_eq!(tool.validate(), Ok(()), "{tool:?}");
        let mesh = carve(&planes, &[tool]);
        let removed = 27.0 - mesh_volume(&mesh);
        let want = closed_form_volume(&tool);
        let ball = tool.kind() == Some(crate::geometry::tool::ToolKind::Ball);
        let across_sweep = tool.sweep() == Some(ToolSweep::AcrossAxis);
        let tolerance = if ball || across_sweep { 0.01 } else { 1e-6 };
        assert!(
            ((removed - want) / want).abs() < tolerance,
            "{tool:?}: removed {removed} vs closed form {want}"
        );
        assert_zero_flux(&mesh, 3.0);

        // The extent of the tool surface along and across the sweep.
        let Some(sweep) = tool.sweep().filter(|&s| s != ToolSweep::None) else {
            continue;
        };
        let axis = DVec3::new(
            f64::from(tool.axis[0]),
            f64::from(tool.axis[1]),
            f64::from(tool.axis[2]),
        );
        let dir = if sweep == ToolSweep::AlongAxis {
            axis
        } else {
            DVec3::new(
                f64::from(tool.sweep_dir[0]),
                f64::from(tool.sweep_dir[1]),
                f64::from(tool.sweep_dir[2]),
            )
        };
        let rmax = f64::from(tool.origin[3])
            .max(f64::from(tool.profile[0]))
            .max(f64::from(tool.profile[1]));
        let stroke = f64::from(tool.profile[2]);
        let ball_tool = tool.kind() == Some(crate::geometry::tool::ToolKind::Ball);
        let unswept_along = match sweep {
            ToolSweep::AlongAxis if ball_tool => 2.0 * rmax,
            ToolSweep::AlongAxis => 2.0 * f64::from(tool.axis[3]),
            _ => 2.0 * rmax,
        };
        let perpendicular = if sweep == ToolSweep::AlongAxis {
            axis.any_orthonormal_vector()
        } else {
            dir.cross(axis).normalize()
        };
        let got_along = tool_extent_along(&mesh, planes.len(), dir);
        let got_across = tool_extent_along(&mesh, planes.len(), perpendicular);
        let swept_extent = 2.0f64.mul_add(stroke, unswept_along);
        assert!(
            (got_along / swept_extent - 1.0).abs() < 0.02,
            "{tool:?}: extent along the sweep {got_along} vs {swept_extent}"
        );
        assert!(
            (got_across / (2.0 * rmax) - 1.0).abs() < 0.02,
            "{tool:?}: extent across the sweep {got_across} vs {}",
            2.0 * rmax
        );
    }
}

/// Every vertex of a tool's tessellated polytope lies inside the box `tool_bounds` reports,
/// for every shape, with and without each sweep, at the production and the coarse segment
/// counts -- the box is what lets a caller skip a mesh build, so it must never be smaller.
#[test]
fn tool_bounds_contain_the_tessellated_polytope_of_every_tool() {
    use crate::geometry::{stone_metrics::tool_bounds, tool::ToolSweep};
    let axis = Vec3::new(0.3, -0.5, 0.8).normalize();
    let centre = Vec3::new(0.2, -0.1, 0.4);
    let shapes = [
        ToolPrimitive::ball(centre, 0.45),
        ToolPrimitive::cylinder(centre, axis, 0.3, 0.8),
        ToolPrimitive::frustum(centre, axis, 0.5, 0.2, 0.6),
        ToolPrimitive::frustum(centre, axis, 0.1, 0.4, 0.7),
        ToolPrimitive::bicone(centre, axis, 0.5, 0.6),
    ];
    for shape in shapes {
        // Perpendicular to this shape's own axis (a ball's is +Z), for the across-axis sweep.
        let own_axis = Vec3::new(shape.axis[0], shape.axis[1], shape.axis[2]);
        let across = own_axis.cross(Vec3::X).normalize();
        let variants = [
            shape,
            shape.with_sweep(ToolSweep::AlongAxis, 0.35, Vec3::ZERO),
            shape.with_sweep(ToolSweep::AcrossAxis, 0.35, across),
        ];
        for tool in variants {
            for segments in [TOOL_SEGMENTS, 8] {
                let bounds = tool_bounds(&tool, segments).expect("a valid tool has bounds");
                let SolidStatus::Closed(mesh) = build_solid_mesh(&tessellate_tool(&tool, segments))
                else {
                    panic!("{tool:?} at {segments} segments must close on its own");
                };
                for (_, ring) in &mesh.rings {
                    for &vertex in ring {
                        for (box_axis, half) in bounds.axes.iter().zip(bounds.half_extents) {
                            let along = (vertex - bounds.centre).dot(*box_axis).abs();
                            assert!(
                                along <= half,
                                "{tool:?} at {segments} segments: vertex {vertex:?} is {along} \
                                 along an axis whose half-extent is {half}"
                            );
                        }
                    }
                }
            }
        }
    }
    // An invalid tool has neither a polytope nor bounds.
    let mut broken = ToolPrimitive::ball(Vec3::ZERO, 0.5);
    broken.origin[3] = f32::NAN;
    assert!(tool_bounds(&broken, TOOL_SEGMENTS).is_none());
}
