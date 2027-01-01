//! Tessellating a tool into a convex polytope (and its bounding box).
//!
//! The half-space lists the carved-mesh construction in the parent module clips
//! against. Split out of the parent module for readability.

use super::Plane;
use crate::geometry::{
    stone_metrics::mesh::TOOL_ICOSPHERE_LEVEL,
    tool::{ToolKind, ToolPrimitive, ToolSweep},
};
use glam::DVec3;
use std::{
    collections::BTreeMap,
    f64::consts::{PI, TAU},
    sync::LazyLock,
};

/// A tool's convex polytope and a bounding sphere around it.
pub(in crate::geometry::stone_metrics) struct Polytope {
    /// Outward half-spaces `n . x <= m`, unit `n`, no duplicates.
    pub planes: Vec<Plane>,
    /// Bounding-sphere centre (the tool's origin).
    pub centre: DVec3,
    /// Bounding-sphere radius: every point of the polytope is within it.
    pub radius: f64,
}

fn dvec3(v: [f32; 4]) -> DVec3 {
    DVec3::new(f64::from(v[0]), f64::from(v[1]), f64::from(v[2]))
}

/// Adds the half-space `n_un . (x - c) <= off` (any positive length of `n_un`),
/// skipping a duplicate of an existing plane.
///
/// Duplicates arise for collinear profile runs and for a zero-length stroke; two
/// coincident planes would otherwise yield two coincident faces, i.e. a doubled
/// surface.
fn add_plane(planes: &mut Vec<Plane>, n_un: DVec3, off: f64, c: DVec3) {
    let len = n_un.length();
    if len <= 1e-12 || !len.is_finite() {
        return;
    }
    let n = n_un / len;
    let m = off / len + n.dot(c);
    if planes
        .iter()
        .any(|&(n2, m2)| n.dot(n2) > 1.0 - 1e-12 && (m - m2).abs() < 1e-9)
    {
        return;
    }
    planes.push((n, m));
}

#[cfg(test)]
thread_local! {
    /// Test probe: how many times an icosphere mesh was built on this thread.
    static ICOSPHERE_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Unit icosphere (vertices on the unit sphere, faces wound outward).
///
/// Deterministic: fixed base mesh, midpoints cached in a `BTreeMap`.
fn icosphere(level: u32) -> (Vec<DVec3>, Vec<[usize; 3]>) {
    #[cfg(test)]
    ICOSPHERE_BUILDS.with(|count| count.set(count.get() + 1));
    let golden = f64::midpoint(1.0, 5.0_f64.sqrt());
    let mut verts: Vec<DVec3> = [
        (-1.0, golden, 0.0),
        (1.0, golden, 0.0),
        (-1.0, -golden, 0.0),
        (1.0, -golden, 0.0),
        (0.0, -1.0, golden),
        (0.0, 1.0, golden),
        (0.0, -1.0, -golden),
        (0.0, 1.0, -golden),
        (golden, 0.0, -1.0),
        (golden, 0.0, 1.0),
        (-golden, 0.0, -1.0),
        (-golden, 0.0, 1.0),
    ]
    .iter()
    .map(|&(px, py, pz)| DVec3::new(px, py, pz).normalize())
    .collect();
    let mut faces: Vec<[usize; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    for _ in 0..level {
        let mut mids: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut mid = |verts: &mut Vec<DVec3>, first: usize, second: usize| -> usize {
            let key = (first.min(second), first.max(second));
            *mids.entry(key).or_insert_with(|| {
                verts.push((verts[first] + verts[second]).normalize());
                verts.len() - 1
            })
        };
        let mut next = Vec::with_capacity(faces.len() * 4);
        for &[a, b, c] in &faces {
            let ab = mid(&mut verts, a, b);
            let bc = mid(&mut verts, b, c);
            let ca = mid(&mut verts, c, a);
            next.push([a, ab, ca]);
            next.push([b, bc, ab]);
            next.push([c, ca, bc]);
            next.push([ab, bc, ca]);
        }
        faces = next;
    }
    // The base list's handedness is not relied on: orient every face outward.
    for f in &mut faces {
        let [a, b, c] = *f;
        if (verts[b] - verts[a])
            .cross(verts[c] - verts[a])
            .dot(verts[a])
            < 0.0
        {
            *f = [a, c, b];
        }
    }
    (verts, faces)
}

/// The unit icosphere at [`TOOL_ICOSPHERE_LEVEL`] with its enclosed volume, built once:
/// every ball tool scales it, and the polytope and the bounds both need its volume.
struct UnitIcosphere {
    planes: Vec<Plane>,
    /// The polyhedron's own volume (below the unit sphere's `4 pi / 3`).
    volume: f64,
}

impl UnitIcosphere {
    fn build() -> Self {
        let (verts, faces) = icosphere(TOOL_ICOSPHERE_LEVEL);
        let volume: f64 = faces
            .iter()
            .map(|&[i, j, k]| verts[i].dot(verts[j].cross(verts[k])) / 6.0)
            .sum();
        let mut planes = Vec::with_capacity(faces.len());
        for [i, j, k] in faces {
            let n = (verts[j] - verts[i]).cross(verts[k] - verts[i]).normalize();
            add_plane(&mut planes, n, n.dot(verts[i]), DVec3::ZERO);
        }
        Self { planes, volume }
    }
}

static UNIT_ICOSPHERE: LazyLock<UnitIcosphere> = LazyLock::new(UnitIcosphere::build);

/// Tessellates `tool` into a convex polytope; `None` for an invalid tool.
pub(in crate::geometry::stone_metrics) fn polytope(
    tool: &ToolPrimitive,
    segments: usize,
) -> Option<Polytope> {
    tool.validate().ok()?;
    let kind = tool.kind()?;
    let sweep = tool.sweep()?;
    let sides = segments.max(3);
    let sides_f = sides as f64;
    // Equal-area polygon radius factor, and the matching apothem (what the
    // half-spaces actually sit at).
    let equal_area = (TAU / (sides_f * (TAU / sides_f).sin())).sqrt();
    let stroke = f64::from(tool.profile[2]);
    let frame = Frame {
        sides,
        sides_f,
        equal_area,
        apothem: equal_area * (PI / sides_f).cos(),
        centre: dvec3(tool.origin),
        axis: dvec3(tool.axis).normalize(),
        stroke,
        swept: sweep != ToolSweep::None && stroke > 0.0,
    };
    Some(if kind == ToolKind::Ball {
        ball_polytope(tool, sweep, &frame)
    } else {
        revolved_polytope(tool, kind, sweep, &frame)
    })
}

/// The polygon, frame and stroke that `polytope` derives once for either tool family.
#[derive(Clone, Copy)]
struct Frame {
    /// Edges of the polygon around the axis.
    sides: usize,
    sides_f: f64,
    equal_area: f64,
    apothem: f64,
    centre: DVec3,
    axis: DVec3,
    stroke: f64,
    swept: bool,
}

/// The polytope of a (possibly swept) ball: the scaled icosphere, plus the flats of a
/// capsule when it sweeps.
fn ball_polytope(tool: &ToolPrimitive, sweep: ToolSweep, frame: &Frame) -> Polytope {
    let Frame {
        sides,
        sides_f,
        apothem,
        centre,
        axis,
        stroke,
        swept,
        ..
    } = *frame;
    let UnitIcosphere {
        planes: unit_planes,
        volume: unit_volume,
    } = &*UNIT_ICOSPHERE;
    let mut planes = Vec::with_capacity(unit_planes.len() + if swept { sides } else { 0 });
    let ball_radius = f64::from(tool.origin[3]);
    // Scale the icosphere to the true sphere's volume so a dimple removes
    // the right amount of stone (the polytope's own volume constant).
    let scale = ball_radius * (4.0 * PI / 3.0 / unit_volume).cbrt();
    let dir = swept.then(|| {
        if sweep == ToolSweep::AlongAxis {
            axis
        } else {
            tool.across_dir(axis)
        }
    });
    for &(normal, offset) in unit_planes {
        // Support function of the Minkowski sum with the segment.
        let shift = dir.map_or(0.0, |sweep_dir| stroke * normal.dot(sweep_dir).abs());
        // Separate roundings: the scaled offset is rounded before the shifts are added.
        let scaled_offset = offset * scale;
        planes.push((normal, scaled_offset + shift + normal.dot(centre)));
    }
    if let Some(sweep_dir) = dir {
        // The cylinder part of the capsule: edge normals of the polygon
        // around the sweep direction. Same radius factor as the ball ends
        // (`scale`, not `r`), so the flats meet the icosphere with no waist.
        let tangent = sweep_dir.any_orthonormal_vector();
        let bitangent = sweep_dir.cross(tangent);
        for edge in 0..sides {
            let phi = TAU * (edge as f64 + 0.5) / sides_f;
            add_plane(
                &mut planes,
                tangent * phi.cos() + bitangent * phi.sin(),
                apothem * scale,
                centre,
            );
        }
    }
    let radius = (scale + if swept { stroke } else { 0.0 }) * (1.0 + 1e-9);
    Polytope {
        planes,
        centre,
        radius,
    }
}

/// The polytope of a profile of revolution (cylinder, frustum, bicone), swept or not.
fn revolved_polytope(
    tool: &ToolPrimitive,
    kind: ToolKind,
    sweep: ToolSweep,
    frame: &Frame,
) -> Polytope {
    let Frame {
        sides,
        sides_f,
        equal_area,
        apothem,
        centre,
        axis,
        stroke,
        swept,
    } = *frame;
    let mut planes = Vec::new();
    let across = swept && sweep == ToolSweep::AcrossAxis;
    let along = if swept && sweep == ToolSweep::AlongAxis {
        stroke
    } else {
        0.0
    };
    let profile = tool.axial_profile(kind, along);
    let profile = profile.as_ref();
    // Cross-section basis. Across a sweep the polygon's first vertex points
    // along the stroke so the two flats parallel to it are polygon vertices.
    let cross_dir = if across {
        tool.across_dir(axis)
    } else {
        axis.any_orthonormal_vector()
    };
    let bitangent = axis.cross(cross_dir);
    for seg in profile.windows(2) {
        let ((z0, r0), (z1, r1)) = (seg[0], seg[1]);
        let k = (r1 - r0) / (z1 - z0);
        for j in 0..sides {
            let phi = TAU * (j as f64 + 0.5) / sides_f;
            let rho = cross_dir * phi.cos() + bitangent * phi.sin();
            let shift = if across {
                stroke * rho.dot(cross_dir).abs()
            } else {
                0.0
            };
            // `rho . q - apothem k z <= apothem (r0 - k z0)`: the polygon's
            // edge plane at the radius the profile has at height `z`.
            // The plane offset is pinned (identity pins, golden volumes): the product is rounded
            // on its own, then the shift is added, so no fused multiply-add moves the last bit.
            let rim_offset = apothem * k.mul_add(-z0, r0);
            add_plane(
                &mut planes,
                rho - axis * (apothem * k),
                rim_offset + shift,
                centre,
            );
        }
        if across {
            // The flats a stadium has parallel to the stroke: the polygon's
            // extreme vertices along `+-v`, which no edge normal covers.
            let (mut e_pos, mut e_neg) = (0.0_f64, 0.0_f64);
            for j in 0..sides {
                let s = (TAU * j as f64 / sides_f).sin();
                e_pos = e_pos.max(s);
                e_neg = e_neg.max(-s);
            }
            for (sign, extent) in [(1.0, e_pos), (-1.0, e_neg)] {
                let fe = equal_area * extent;
                add_plane(
                    &mut planes,
                    bitangent * sign - axis * (fe * k),
                    fe * k.mul_add(-z0, r0),
                    centre,
                );
            }
        }
    }
    let (z_lo, z_hi) = (profile[0].0, profile[profile.len() - 1].0);
    add_plane(&mut planes, -axis, -z_lo, centre);
    add_plane(&mut planes, axis, z_hi, centre);

    let z_ext = profile.iter().fold(0.0_f64, |acc, pt| acc.max(pt.0.abs()));
    let r_ext = profile.iter().fold(0.0_f64, |acc, pt| acc.max(pt.1));
    let radius =
        (z_ext.hypot(equal_area * r_ext) + if across { stroke } else { 0.0 }) * (1.0 + 1e-9);
    Polytope {
        planes,
        centre,
        radius,
    }
}

/// An oriented box that contains a tool's tessellated polytope.
///
/// A quick, conservative stand-in for the polytope when a caller only needs to know
/// where it cannot be: separated boxes mean separated tools, and a plane the whole box
/// lies inside cannot cut the tool.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolBounds {
    /// The box centre: the tool's origin.
    pub centre: DVec3,
    /// Orthonormal box axes: the tool axis, then the sweep direction (any perpendicular
    /// of the axis for a tool that does not sweep across it), then their cross product.
    pub axes: [DVec3; 3],
    /// Half the box's length along each of [`Self::axes`].
    pub half_extents: [f64; 3],
}

/// The [`ToolBounds`] of the polytope [`polytope`] builds for `tool` at `segments`;
/// `None` for an invalid tool (which has no polytope either).
///
/// Mirrors [`polytope`]'s own construction: the polygon around the axis has the
/// equal-area circumradius, a swept tool adds its half-stroke along the stroke, and a
/// ball's icosphere is scaled to the sphere's volume. A relative `1e-9` keeps the box
/// outside the polytope against rounding.
pub(in crate::geometry::stone_metrics) fn bounds(
    tool: &ToolPrimitive,
    segments: usize,
) -> Option<ToolBounds> {
    tool.validate().ok()?;
    let kind = tool.kind()?;
    let sweep = tool.sweep()?;
    let nf = segments.max(3) as f64;
    let equal_area = (TAU / (nf * (TAU / nf).sin())).sqrt();
    let centre = dvec3(tool.origin);
    let axis = dvec3(tool.axis).normalize();
    let stroke = f64::from(tool.profile[2]);
    let swept = sweep != ToolSweep::None && stroke > 0.0;
    let across = swept && sweep == ToolSweep::AcrossAxis;
    let along = if swept && sweep == ToolSweep::AlongAxis {
        stroke
    } else {
        0.0
    };
    let cross_dir = if across {
        tool.across_dir(axis)
    } else {
        axis.any_orthonormal_vector()
    };
    let bitangent = axis.cross(cross_dir);
    let half: [f64; 3] = if kind == ToolKind::Ball {
        let scale = f64::from(tool.origin[3]) * (4.0 * PI / 3.0 / UNIT_ICOSPHERE.volume).cbrt();
        // A swept ball is a capsule: its flats sit on a polygon of the equal-area
        // circumradius around the stroke, and the ends reach `stroke` further.
        let wide = if swept { equal_area * scale } else { scale };
        let long = if swept { scale + stroke } else { scale };
        match sweep {
            ToolSweep::AlongAxis if swept => [long, wide, wide],
            ToolSweep::AcrossAxis if swept => [wide, long, wide],
            _ => [scale; 3],
        }
    } else {
        let profile = tool.axial_profile(kind, along);
        let profile = profile.as_ref();
        let z_ext = profile.iter().fold(0.0_f64, |acc, pt| acc.max(pt.0.abs()));
        let r_ext = profile.iter().fold(0.0_f64, |acc, pt| acc.max(pt.1));
        let radial = equal_area * r_ext;
        [z_ext, radial + if across { stroke } else { 0.0 }, radial]
    };
    Some(ToolBounds {
        centre,
        axes: [axis, cross_dir, bitangent],
        half_extents: half.map(|extent| extent * (1.0 + 1e-9)),
    })
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::{ICOSPHERE_BUILDS, UNIT_ICOSPHERE, UnitIcosphere, bounds, dvec3, polytope};
    use crate::geometry::{
        stone_metrics::TOOL_SEGMENTS,
        tool::{ToolPrimitive, ToolSweep},
    };
    use std::{
        cell::Cell,
        f64::consts::{PI, TAU},
        sync::LazyLock,
    };

    #[test]
    fn tessellated_axial_sweep_uses_the_same_analytic_sections() {
        use crate::geometry::tool::cutter_regressions::{profiles, sections};

        let section = |poly: &super::Polytope, z: f64| {
            poly.planes
                .iter()
                .filter(|(n, _)| n.x > 0.0)
                .map(|(n, d)| (d - n.z * z) / n.x)
                .fold(f64::INFINITY, f64::min)
        };
        let cylinder = ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 1.0, 1.0);
        let unit_radius = section(&polytope(&cylinder, TOOL_SEGMENTS).unwrap(), 0.0);
        for tool in profiles() {
            let mesh = polytope(&tool, TOOL_SEGMENTS).unwrap();
            for (z, expected) in sections(&tool) {
                if let Some(radius) = expected {
                    let actual = section(&mesh, f64::from(z) * f64::from(tool.axis[2]));
                    assert!(
                        (-unit_radius).mul_add(radius, actual).abs() <= 2e-7,
                        "{tool:?} z={z}"
                    );
                }
            }
        }
    }

    /// The shared support directions are checked per call, with no process-global build
    /// counter that parallel tests could move: every ball polytope, at every scale, carries the
    /// very normals of the one unit icosphere.
    #[test]
    fn ball_support_directions_are_built_once_and_shared_at_each_scale() {
        let first = ToolPrimitive::ball(Vec3::new(0.1, -0.2, 0.3), 0.3);
        let second = ToolPrimitive::ball(Vec3::new(-0.2, 0.1, 0.05), 0.6);
        for _ in 0..4 {
            let a = polytope(&first, TOOL_SEGMENTS).expect("valid ball");
            let b = polytope(&second, TOOL_SEGMENTS).expect("valid ball");
            assert_eq!(a.planes.len(), 320);
            assert_eq!(a.planes.len(), b.planes.len());
            for (plane, unit) in a.planes.iter().zip(&UNIT_ICOSPHERE.planes) {
                assert_eq!(plane.0, unit.0, "a ball uses the shared unit directions");
            }
            for (&(n, da), &(m, db)) in a.planes.iter().zip(&b.planes) {
                assert_eq!(n, m);
                assert!((n.length_squared() - 1.0).abs() < 1e-14);
                let translated_a = da - n.dot(a.centre);
                let translated_b = db - n.dot(b.centre);
                assert!(2.0_f64.mul_add(translated_a, -translated_b).abs() < 1e-14);
            }
        }
    }

    /// With the shared icosphere warm, bounding and tessellating ball
    /// tools build no sphere. A call that builds its own copy of the sphere, while the shared
    /// one stays where it is, is counted here. The counter is per thread.
    #[test]
    fn bounds_and_mesh_creation_build_no_sphere_once_it_is_warm() {
        // A cold construction is counted, so the zero below is a measurement.
        let before = ICOSPHERE_BUILDS.with(Cell::get);
        let cold = UnitIcosphere::build();
        assert_eq!(ICOSPHERE_BUILDS.with(Cell::get) - before, 1);
        assert_eq!(cold.planes.len(), 320);

        LazyLock::force(&UNIT_ICOSPHERE);
        let before = ICOSPHERE_BUILDS.with(Cell::get);
        let mut scales = Vec::new();
        for i in 0..20_u8 {
            let step = f32::from(i);
            let centre = Vec3::splat(0.01 * step);
            let radius = step.mul_add(0.01, 0.1);
            let tool = ToolPrimitive::ball(centre, radius);
            let mesh = polytope(&tool, TOOL_SEGMENTS).expect("a valid ball has a polytope");
            let boxed = bounds(&tool, TOOL_SEGMENTS).expect("a valid ball has bounds");

            // The sphere is inscribed before scaling to the true volume, so its vertices
            // reach a little past the ball's radius.
            let [reach, second, third] = boxed.half_extents;
            assert_eq!([second, third], [reach; 2]);
            let scale = reach / f64::from(radius);
            assert!(scale > 1.0 && scale < 1.03, "ball {i}: {scale}");
            scales.push(scale);
            assert_eq!(mesh.planes.len(), 320);
            assert_eq!(boxed.centre, centre.as_dvec3());
            assert_eq!(mesh.centre, centre.as_dvec3());
            assert!((mesh.radius - reach).abs() < 1e-8);
            for &(normal, offset) in &mesh.planes {
                let distance = offset - normal.dot(mesh.centre);
                assert!(distance > 0.95 * reach && distance < reach, "ball {i}");
            }

            // Swept across its axis the ball is a capsule: longer by the half-stroke.
            let swept = tool.with_sweep(ToolSweep::AcrossAxis, 0.2, Vec3::X);
            let capsule = polytope(&swept, TOOL_SEGMENTS).expect("a valid capsule");
            let [wide, long, deep] = bounds(&swept, TOOL_SEGMENTS)
                .expect("a capsule has bounds")
                .half_extents;
            assert!((long - reach - f64::from(0.2_f32)).abs() < 1e-8, "ball {i}");
            assert_eq!(wide.to_bits(), deep.to_bits());
            assert!(wide > reach && wide < 1.02 * reach, "ball {i}: {wide}");
            assert!(capsule.planes.len() > 320);
            assert!((capsule.radius - long).abs() < 1e-8);
        }
        assert_eq!(
            ICOSPHERE_BUILDS.with(Cell::get),
            before,
            "a ball tool built a sphere again"
        );
        // One sphere, so one scale for every radius.
        assert!(scales.iter().all(|s| (s - scales[0]).abs() < 1e-9));
    }

    /// The `rim_offset` local of `polytope` is bit-identical to the expression it
    /// replaced. The plane offset of a rim facet is `apothem * k.mul_add(-z0, r0)` rounded on its
    /// own, then `+ shift`, then divided by the normal's length and added to `n . c` in
    /// `add_plane`. A swept frustum has a non-zero `shift` on every facet, so a fused or
    /// regrouped form moves the last bit of some offset.
    #[test]
    fn the_rim_plane_offsets_of_a_swept_frustum_follow_the_pinned_arithmetic() {
        let tool = ToolPrimitive::frustum(Vec3::new(0.1, 0.2, 0.3), Vec3::Z, 0.2, 0.45, 0.5)
            .with_sweep(ToolSweep::AcrossAxis, 0.2, Vec3::X);
        let got = polytope(&tool, TOOL_SEGMENTS).expect("a valid frustum has a polytope");
        let sides = TOOL_SEGMENTS.max(3);
        let nf = sides as f64;
        let equal_area = (TAU / (nf * (TAU / nf).sin())).sqrt();
        let apothem = equal_area * (PI / nf).cos();
        let centre = dvec3(tool.origin);
        let axis = dvec3(tool.axis).normalize();
        let cross_dir = dvec3(tool.sweep_dir).normalize();
        let bitangent = axis.cross(cross_dir);
        let hl = f64::from(tool.axis[3]);
        let (z0, r0) = (-hl, f64::from(tool.profile[0]));
        let slope = (f64::from(tool.profile[1]) - r0) / (hl - z0);
        let stroke = f64::from(tool.profile[2]);
        assert!(got.planes.len() >= sides, "one rim facet per polygon edge");
        for (j, &(normal, offset)) in got.planes.iter().take(sides).enumerate() {
            let phi = TAU * (j as f64 + 0.5) / nf;
            let rho = cross_dir * phi.cos() + bitangent * phi.sin();
            let shift = stroke * rho.dot(cross_dir).abs();
            let rim_offset = apothem * slope.mul_add(-z0, r0);
            let unnormalised = rho - axis * (apothem * slope);
            let len = unnormalised.length();
            let expected_normal = unnormalised / len;
            let expected = (rim_offset + shift) / len + expected_normal.dot(centre);
            assert_eq!(normal, expected_normal, "facet {j} normal");
            assert_eq!(offset.to_bits(), expected.to_bits(), "facet {j} offset");
        }
    }
}
