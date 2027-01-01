//! Tests for [`super`].

use super::*;

/// xorshift32, as in the other seeded generators in this workspace.
struct Rng(u32);

impl Rng {
    fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }

    /// Uniform in `[-1, 1)`.
    fn signed(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }

    fn unit_vec(&mut self) -> Vec3 {
        loop {
            let v = Vec3::new(self.signed(), self.signed(), self.signed());
            let l = v.length();
            if (0.1..=1.0).contains(&l) {
                return v / l;
            }
        }
    }
}

fn base_tool(kind: ToolKind) -> ToolPrimitive {
    let centre = Vec3::new(0.1, -0.2, 0.15);
    let axis = Vec3::new(0.3, 0.5, 0.8).normalize();
    match kind {
        ToolKind::Ball => ToolPrimitive::ball(centre, 0.4),
        ToolKind::Cylinder => ToolPrimitive::cylinder(centre, axis, 0.3, 0.5),
        ToolKind::Frustum => ToolPrimitive::frustum(centre, axis, 0.2, 0.45, 0.5),
        ToolKind::Bicone => ToolPrimitive::bicone(centre, axis, 0.45, 0.5),
    }
}

fn with_sweep_kind(t: ToolPrimitive, sweep: ToolSweep) -> ToolPrimitive {
    let axis = t.axis_vec();
    let dir = axis.any_orthonormal_vector();
    t.with_sweep(sweep, 0.3, dir)
}

#[test]
fn tool_primitive_layout_is_80_bytes_and_16_aligned() {
    assert_eq!(std::mem::size_of::<ToolPrimitive>(), 80);
    assert_eq!(std::mem::align_of::<ToolPrimitive>(), 16);
}

#[test]
fn tool_kind_and_sweep_round_trip_through_u32_and_reject_unknown_values() {
    for k in [
        ToolKind::Ball,
        ToolKind::Cylinder,
        ToolKind::Frustum,
        ToolKind::Bicone,
    ] {
        assert_eq!(ToolKind::try_from(k as u32), Ok(k));
    }
    for s in [ToolSweep::None, ToolSweep::AlongAxis, ToolSweep::AcrossAxis] {
        assert_eq!(ToolSweep::try_from(s as u32), Ok(s));
    }
    assert_eq!(ToolKind::try_from(4), Err(4));
    assert_eq!(ToolSweep::try_from(9), Err(9));
}

#[test]
fn tool_primitive_validate_rejects_each_bad_field() {
    let good = base_tool(ToolKind::Cylinder);
    assert_eq!(good.validate(), Ok(()));
    for sweep in [ToolSweep::AlongAxis, ToolSweep::AcrossAxis] {
        assert_eq!(with_sweep_kind(good, sweep).validate(), Ok(()));
    }

    let mut t = good;
    t.origin[1] = f32::NAN;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::NonFinite));
    let mut t = good;
    t.axis[3] = f32::INFINITY;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::NonFinite));

    let mut t = good;
    t.origin[3] = -0.1;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::NonPositiveRadius));
    let mut t = good;
    t.origin[3] = 0.0;
    t.profile[0] = 0.0;
    t.profile[1] = 0.0;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::NonPositiveRadius));
    let mut t = good;
    t.axis[3] = 0.0;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::NonPositiveRadius));
    let mut t = good;
    t.profile[2] = -1.0;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::NonPositiveRadius));

    let mut t = good;
    t.axis[0] *= 1.5;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::AxisNotUnit));
    let across = with_sweep_kind(good, ToolSweep::AcrossAxis);
    let mut t = across;
    t.sweep_dir = [t.axis[0], t.axis[1], t.axis[2], 0.0];
    assert_eq!(t.validate(), Err(ToolPrimitiveError::AxisNotUnit));

    let mut t = good;
    t.kind = 7;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::UnknownKind(7)));
    let mut t = good;
    t.sweep_kind = 5;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::UnknownSweep(5)));

    let t = ToolPrimitive {
        pad: [0, 1],
        ..good
    };
    assert_eq!(t.validate(), Err(ToolPrimitiveError::PaddingNotZero));
    let mut t = good;
    t.profile[3] = 1.0;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::PaddingNotZero));
    let mut t = good;
    t.sweep_dir[3] = 1.0;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::PaddingNotZero));
}

/// A bicone whose rim is below the mean of its end radii (an hourglass) and radius
/// lanes a kind does not read but that disagree with the radius they stand for are refused,
/// so the CPU and the WGSL twin cannot read different radii from one record.
#[test]
fn validate_rejects_a_non_convex_bicone_and_radius_lanes_that_disagree() {
    let mut hourglass = base_tool(ToolKind::Bicone);
    hourglass.profile[0] = 0.5;
    hourglass.profile[1] = 0.5;
    assert_eq!(
        hourglass.validate(),
        Err(ToolPrimitiveError::InconsistentRadii)
    );
    let mut swept = with_sweep_kind(hourglass, ToolSweep::AlongAxis);
    swept.profile[2] = 0.3;
    assert_eq!(swept.validate(), Err(ToolPrimitiveError::InconsistentRadii));

    let mut convex = base_tool(ToolKind::Bicone);
    convex.profile[0] = 0.2;
    convex.profile[1] = 0.6;
    assert_eq!(convex.validate(), Ok(()));

    for kind in [ToolKind::Ball, ToolKind::Cylinder] {
        let mut t = base_tool(kind);
        t.profile[1] = 0.9;
        assert_eq!(t.validate(), Err(ToolPrimitiveError::InconsistentRadii));
        t.profile = [0.0; 4];
        assert_eq!(t.validate(), Ok(()), "a zero lane is accepted");
    }
    let mut frustum = base_tool(ToolKind::Frustum);
    frustum.origin[3] = 0.9;
    assert_eq!(
        frustum.validate(),
        Err(ToolPrimitiveError::InconsistentRadii)
    );
}

#[test]
fn a_ray_along_the_axis_of_a_cone_tool_crosses_it_cap_to_cap() {
    let ray = Ray {
        origin: Vec3::new(0.0, 0.0, -2.0),
        dir: Vec3::Z,
    };
    for tool in [
        ToolPrimitive::frustum(Vec3::ZERO, Vec3::Z, 0.2, 0.4, 0.5),
        ToolPrimitive::bicone(Vec3::ZERO, Vec3::Z, 0.45, 0.5),
    ] {
        let (lo, hi) = tool.ray_interval(ray).expect("the axis ray is inside");
        assert!(
            (lo - 1.5).abs() < 1e-4 && (hi - 2.5).abs() < 1e-4,
            "{lo} {hi}"
        );
    }
}

#[test]
fn tool_interval_agrees_with_point_classification_on_seeded_rays() {
    let mut rng = Rng(0x9E37_79B9);
    for kind in [
        ToolKind::Ball,
        ToolKind::Cylinder,
        ToolKind::Frustum,
        ToolKind::Bicone,
    ] {
        for sweep in [ToolSweep::None, ToolSweep::AlongAxis, ToolSweep::AcrossAxis] {
            let tool = with_sweep_kind(base_tool(kind), sweep);
            assert_eq!(tool.validate(), Ok(()), "{kind:?} {sweep:?}");
            let centre = tool.centre();
            let scale = tool.origin[3].max(tool.profile[0]).max(tool.profile[1]);
            let mut hit_rays = 0usize;
            for _ in 0..10_000 {
                let from = centre + rng.unit_vec() * 3.0;
                let aim = centre + rng.unit_vec() * (0.9 * rng.signed().abs());
                let ray = Ray {
                    origin: from,
                    dir: (aim - from).normalize(),
                };
                let interval = tool.ray_interval(ray);
                hit_rays += usize::from(interval.is_some());
                for i in 0..64u32 {
                    let t = 1.0 + 4.0 * (i as f32 + 0.5) / 64.0;
                    let p = ray.origin + ray.dir * t;
                    if tool.boundary_gap(p) < 1e-4 * scale {
                        continue;
                    }
                    let in_interval = interval.is_some_and(|(c, d)| t >= c && t <= d);
                    assert_eq!(
                        in_interval,
                        tool.contains(p),
                        "{kind:?} {sweep:?} t={t} interval={interval:?}"
                    );
                }
            }
            assert!(
                hit_rays > 500,
                "{kind:?} {sweep:?}: only {hit_rays} rays hit, the test would be vacuous"
            );
        }
    }
}

#[test]
fn stone_geometry_counts_planes_and_tools_and_reports_convexity() {
    let planes = [GpuFacetPlane::new(Vec3::X, -1.0)];
    let tools = [ToolPrimitive::ball(Vec3::ZERO, 0.1)];
    let convex = StoneGeometry::planes_only(&planes);
    assert!(convex.is_convex());
    assert_eq!(convex.facet_count(), 1);
    let carved = StoneGeometry {
        planes: &planes,
        tools: &tools,
    };
    assert!(!carved.is_convex());
    assert_eq!(carved.facet_count(), 2);
}

#[test]
fn with_sweep_none_clears_the_stroke_lane() {
    let t = base_tool(ToolKind::Cylinder).with_sweep(ToolSweep::None, 0.3, Vec3::X);
    assert_eq!(t.profile[2], 0.0);
    assert_eq!(t.sweep_dir, [0.0; 4]);
    let swept = base_tool(ToolKind::Cylinder).with_sweep(ToolSweep::AlongAxis, 0.3, Vec3::X);
    assert_eq!(swept.profile[2], 0.3);
}

#[test]
fn a_stroke_lane_under_no_sweep_changes_no_result() {
    let mut rng = Rng(0x1234_5678);
    for kind in [
        ToolKind::Ball,
        ToolKind::Cylinder,
        ToolKind::Frustum,
        ToolKind::Bicone,
    ] {
        let clean = base_tool(kind);
        let mut stroked = clean;
        stroked.profile[2] = 0.3;
        let centre = clean.centre();
        for _ in 0..500 {
            let from = centre + rng.unit_vec() * 3.0;
            let aim = centre + rng.unit_vec() * 0.5;
            let ray = Ray {
                origin: from,
                dir: (aim - from).normalize(),
            };
            assert_eq!(
                stroked
                    .ray_interval(ray)
                    .map(|(c, d)| (c.to_bits(), d.to_bits())),
                clean
                    .ray_interval(ray)
                    .map(|(c, d)| (c.to_bits(), d.to_bits())),
                "{kind:?}"
            );
            let p = centre + rng.unit_vec() * 0.6;
            assert_eq!(stroked.contains(p), clean.contains(p), "{kind:?}");
        }
    }
}

/// At the seam where the swept ball's end sphere and its cylinder both read zero, the first
/// piece in the list (the sphere, with its radial normal) wins; an unknown kind falls back to `+Z`.
#[test]
fn outward_normal_breaks_seam_ties_by_piece_order_and_falls_back_for_an_unknown_kind() {
    let swept =
        ToolPrimitive::ball(Vec3::ZERO, 0.25).with_sweep(ToolSweep::AlongAxis, 0.5, Vec3::ZERO);
    assert_eq!(swept.outward_normal(Vec3::new(0.25, 0.0, 0.5)), Vec3::X);

    let mut unknown = base_tool(ToolKind::Ball);
    unknown.kind = 9;
    assert_eq!(unknown.outward_normal(Vec3::ZERO), Vec3::Z);
}

/// Checks `tool.ray_interval(ray)` against `contains` at samples along the ray.
fn assert_interval_matches_contains(tool: &ToolPrimitive, ray: Ray, label: &str) {
    let interval = tool.ray_interval(ray);
    let scale = tool.origin[3].max(tool.profile[0]).max(tool.profile[1]);
    for i in 0..200u32 {
        let t = 6.0 * (i as f32 + 0.5) / 200.0;
        let p = ray.origin + ray.dir * t;
        if tool.boundary_gap(p) < 1e-3 * scale {
            continue;
        }
        let inside = interval.is_some_and(|(c, d)| t >= c && t <= d);
        assert_eq!(
            inside,
            tool.contains(p),
            "{label}: t={t} interval={interval:?}"
        );
    }
}

#[test]
fn a_ray_parallel_to_a_generator_takes_the_linear_branch() {
    // Generators of this frustum rise 0.2 in radius per unit of axis; a ray in the
    // x-z plane along `(0.2, 0, 1)` is parallel to the +x one, and starts at
    // x = -0.3 so that it crosses the whole cap range inside the cone.
    let tool = ToolPrimitive::frustum(Vec3::ZERO, Vec3::Z, 0.2, 0.4, 0.5);
    let ray = Ray {
        origin: Vec3::new(-0.3, 0.0, -2.0),
        dir: Vec3::new(0.2, 0.0, 1.0).normalize(),
    };
    let (lo, hi) = tool.ray_interval(ray).expect("the ray crosses the frustum");
    assert!(hi > lo);
    assert_interval_matches_contains(&tool, ray, "parallel to a generator");
}

#[test]
fn a_tangent_ray_reports_no_interval() {
    let tool = ToolPrimitive::ball(Vec3::ZERO, 0.5);
    let ray = Ray {
        origin: Vec3::new(0.5, 0.0, -2.0),
        dir: Vec3::Z,
    };
    assert_eq!(tool.ray_interval(ray), None);
}

/// A ray along the axis of a frustum (`disc == 0`, `qa < 0`) is inside the double
/// cone for every `t`, so the cap range is returned instead of no interval.
#[test]
fn a_ray_steeper_than_the_cone_keeps_the_whole_cap_range() {
    // The axis ray never leaves the double cone: no roots, the cap range is inside.
    let ray = Ray {
        origin: Vec3::new(0.0, 0.0, -2.0),
        dir: Vec3::Z,
    };
    let (lo, hi) = interval::frustum_interval(
        ray.origin.as_dvec3(),
        ray.dir.as_dvec3(),
        Vec3::Z.as_dvec3(),
        0.5,
        0.2,
        0.4,
    )
    .expect("the axis ray is inside");
    assert!(
        (lo - 1.5).abs() < 1e-5 && (hi - 2.5).abs() < 1e-5,
        "{lo} {hi}"
    );
}

/// The tools and rays of G4's axis tests: cones and bicones centred at the origin, and rays
/// along the tool axis (forward and reversed) at the lateral offsets that matter: exactly on the
/// axis and inside the band beside it where the quadratic's roots are refused. Each case is
/// `(label, tool, ray)`; every ray passes through the tool's body.
pub(super) fn on_axis_cone_cases() -> Vec<(String, ToolPrimitive, Ray)> {
    let tilted = Vec3::new(0.3, 0.9, 0.4).normalize();
    let mut cone = ToolPrimitive::frustum(Vec3::ZERO, Vec3::Z, 0.0, 0.4, 0.5);
    if cone.validate().is_err() {
        cone = ToolPrimitive::frustum(Vec3::ZERO, Vec3::Z, 1e-3, 0.4, 0.5);
    }
    let tools = [
        (
            "frustum 0.2 -> 0.4",
            ToolPrimitive::frustum(Vec3::ZERO, Vec3::Z, 0.2, 0.4, 0.5),
        ),
        (
            "frustum 0.4 -> 0.2",
            ToolPrimitive::frustum(Vec3::ZERO, Vec3::Z, 0.4, 0.2, 0.5),
        ),
        ("cone 0 -> 0.4", cone),
        (
            "bicone",
            ToolPrimitive::bicone(Vec3::ZERO, Vec3::Z, 0.4, 0.5),
        ),
        (
            "tilted bicone",
            ToolPrimitive::bicone(Vec3::ZERO, tilted, 0.4, 0.5),
        ),
    ];
    let mut cases = Vec::new();
    for (name, tool) in tools {
        assert_eq!(tool.validate(), Ok(()), "{name}");
        let axis = tool.axis_vec();
        let across = axis.any_orthonormal_vector();
        for offset in [0.0_f32, 1e-5, 1e-4, 4.5e-4, 1e-3] {
            let lateral = across * offset;
            let forward = Ray {
                origin: -axis * 2.0 + lateral,
                dir: axis,
            };
            let reversed = Ray {
                origin: axis * 2.0 + lateral,
                dir: -axis,
            };
            cases.push((format!("{name}, offset {offset}"), tool, forward));
            cases.push((format!("{name}, offset {offset}, reversed"), tool, reversed));
        }
    }
    cases
}

/// A ray along the axis of a cone, a frustum or a bicone, or inside the band of about
/// `4.5e-4` beside it, crosses the tool through the public path (`ToolPrimitive::ray_interval`,
/// pieces included): the interval is there, it spans the whole tool on the axis (the two halves
/// of a bicone join), and it agrees with `contains`. Removing the `qa < 0` branch of
/// `frustum_interval` gives no interval for these rays.
#[test]
fn a_ray_on_or_beside_the_axis_of_a_cone_or_bicone_crosses_the_tool() {
    for (label, tool, ray) in on_axis_cone_cases() {
        let (lo, hi) = tool
            .ray_interval(ray)
            .unwrap_or_else(|| panic!("{label}: no interval"));
        let on_axis = ray.origin.cross(ray.dir).length() < 1e-9;
        if on_axis {
            assert!(
                (lo - 1.5).abs() < 1e-4 && (hi - 2.5).abs() < 1e-4,
                "{label}: the whole tool length, got {lo} {hi}"
            );
        } else {
            assert!(hi > lo, "{label}: {lo} {hi}");
        }
        assert_interval_matches_contains(&tool, ray, &label);
    }
}

#[test]
fn a_ray_along_the_sweep_direction_crosses_the_wedge_and_its_end_cylinders() {
    let ray = Ray {
        origin: Vec3::new(-2.0, 0.0, 0.0),
        dir: Vec3::X,
    };
    let wedge = interval::WedgeShape {
        axis: Vec3::Z.as_dvec3(),
        dir: Vec3::X.as_dvec3(),
        half_length: 0.5,
        stroke: 0.25,
        r0: 0.3,
        r1: 0.3,
    };
    let (lo, hi) = interval::wedge_interval(ray.origin.as_dvec3(), ray.dir.as_dvec3(), wedge)
        .expect("the ray runs through the wedge");
    assert!(
        (lo - 1.75).abs() < 1e-5 && (hi - 2.25).abs() < 1e-5,
        "{lo} {hi}"
    );

    let tool = ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 0.3, 0.5).with_sweep(
        ToolSweep::AcrossAxis,
        0.25,
        Vec3::X,
    );
    let (lo, hi) = tool.ray_interval(ray).expect("the swept tool is hit");
    assert!(
        (lo - 1.45).abs() < 1e-4 && (hi - 2.55).abs() < 1e-4,
        "{lo} {hi}"
    );
    assert_interval_matches_contains(&tool, ray, "swept cylinder along its sweep");
}

#[test]
fn validate_tolerances_sit_where_the_docs_say() {
    let good = ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 0.3, 0.5);

    let mut t = good;
    t.axis[2] = 1.0 + 0.9e-4;
    assert_eq!(t.validate(), Ok(()));
    t.axis[2] = 1.0 + 1.1e-4;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::AxisNotUnit));

    let across = good.with_sweep(ToolSweep::AcrossAxis, 0.3, Vec3::X);
    let mut t = across;
    t.sweep_dir[2] = 0.9e-4;
    assert_eq!(t.validate(), Ok(()));
    t.sweep_dir[2] = 1.1e-4;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::AxisNotUnit));

    let radius = good.origin[3];
    let mut t = good;
    // The radii sit 0.9e-6 and 1.1e-6 either side of the tolerance, so the rounding of the
    // separate multiply and add is part of the test: the products are named, never fused.
    let inside = 0.9e-6 * radius;
    let outside = 1.1e-6 * radius;
    t.profile[1] = radius + inside;
    assert_eq!(t.validate(), Ok(()));
    t.profile[1] = radius + outside;
    assert_eq!(t.validate(), Err(ToolPrimitiveError::InconsistentRadii));
}
