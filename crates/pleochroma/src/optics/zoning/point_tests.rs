//! Tests for `ZoneKernel::zone_index_at` and its f32 twin.
//!
//! Property tests use a fixed seed (a splitmix64 generator, no dependency).

use super::{
    MAX_ZONES, ZoneFrame, ZoneKernel, ZoneKernelF32, ZoneShape, ZonedAbsorption,
    test_support::{Rng, absorb, build, cube_shape, test_frame, unit},
};
use crate::optics::materials::ametrine_zoning;
use glam::{DVec3, Vec3};
use std::f64::consts::{FRAC_PI_2, TAU};

fn analytic_shapes() -> Vec<(&'static str, Vec<ZoneShape>)> {
    vec![
        (
            "half space",
            vec![ZoneShape::HalfSpace {
                normal: unit(0.3, 0.5, 0.8),
                offset: 0.2,
            }],
        ),
        (
            "slab",
            vec![ZoneShape::Slab {
                normal: unit(-0.6, 0.2, 0.7),
                offset_min: -0.4,
                offset_max: 0.9,
            }],
        ),
        (
            "tube",
            vec![ZoneShape::CoaxialCylinder {
                axis_point: DVec3::new(0.3, 0.1, -0.2),
                axis_dir: unit(0.2, -0.5, 0.9),
                r_in: 0.5,
                r_out: 1.4,
            }],
        ),
        (
            "prism 3",
            vec![ZoneShape::CoaxialPrism {
                axis_point: DVec3::new(0.1, -0.2, 0.0),
                axis_dir: unit(-0.4, 0.3, 0.8),
                n_sides: 3,
                r_in: 0.0,
                r_out: 1.0,
                phase: 0.4,
            }],
        ),
        (
            "prism 6 tube",
            vec![ZoneShape::CoaxialPrism {
                axis_point: DVec3::ZERO,
                axis_dir: unit(0.7, 0.1, -0.3),
                n_sides: 6,
                r_in: 0.5,
                r_out: 1.5,
                phase: 0.1,
            }],
        ),
        (
            "sector narrow",
            vec![ZoneShape::Sector {
                axis_point: DVec3::ZERO,
                axis_dir: unit(0.1, 0.9, 0.4),
                angle_from: 0.3,
                angle_to: 1.3,
            }],
        ),
        (
            "sector wide",
            vec![ZoneShape::Sector {
                axis_point: DVec3::new(0.2, 0.0, 0.1),
                axis_dir: unit(0.5, -0.4, 0.6),
                angle_from: -1.0,
                angle_to: 3.2,
            }],
        ),
        (
            "three overlapping",
            vec![
                ZoneShape::HalfSpace {
                    normal: unit(0.1, 0.2, 1.0),
                    offset: -0.3,
                },
                ZoneShape::CoaxialCylinder {
                    axis_point: DVec3::ZERO,
                    axis_dir: unit(1.0, 0.3, 0.2),
                    r_in: 0.0,
                    r_out: 1.2,
                },
                ZoneShape::Slab {
                    normal: unit(0.0, 1.0, 0.2),
                    offset_min: -0.5,
                    offset_max: 0.6,
                },
            ],
        ),
    ]
}

/// The index of the largest entry of `lengths[..=zones]` (the first on a tie).
fn argmax(lengths: &[f64; MAX_ZONES + 1]) -> usize {
    let mut best = 0;
    for (i, &l) in lengths.iter().enumerate() {
        if l > lengths[best] {
            best = i;
        }
    }
    best
}

/// For random points, the index equals the zone the whole of a very short segment lands in.
/// Returns how many samples were decisive (the segment stayed in one zone).
fn check_against_lengths(name: &str, z: &ZonedAbsorption, samples: usize, seed: u64) -> usize {
    const SEGMENT: f64 = 1.0e-5;
    let kernel = ZoneKernel::new(z);
    let mut rng = Rng(seed);
    let mut decisive = 0;
    for _ in 0..samples {
        let p = rng.point(2.0);
        let to = p + rng.direction() * SEGMENT;
        let lengths = kernel.lengths(p, to);
        let k = argmax(&lengths);
        if lengths[k] < SEGMENT * (1.0 - 1.0e-6) {
            continue; // the segment crosses a boundary
        }
        decisive += 1;
        assert_eq!(
            kernel.zone_index_at(p),
            k,
            "{name}: point {p:?} lengths {lengths:?}"
        );
    }
    decisive
}

#[test]
fn index_agrees_with_lengths_on_a_short_segment_inside_one_zone() {
    for (name, shapes) in analytic_shapes() {
        for frame in [ZoneFrame::IDENTITY, test_frame()] {
            let z = build(shapes.clone(), frame, 0.0);
            let decisive = check_against_lengths(name, &z, 400, 7);
            assert!(decisive >= 360, "{name}: only {decisive} decisive samples");
        }
    }
}

#[test]
fn every_shape_kind_has_hand_checked_points() {
    let k = |shape: ZoneShape| ZoneKernel::new(&build(vec![shape], ZoneFrame::IDENTITY, 0.0));
    let at = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);

    let half = k(ZoneShape::HalfSpace {
        normal: DVec3::X,
        offset: 0.5,
    });
    assert_eq!(half.zone_index_at(at(1.0, 3.0, -2.0)), 1);
    assert_eq!(half.zone_index_at(at(0.0, 0.0, 0.0)), 0);

    let slab = k(ZoneShape::Slab {
        normal: DVec3::Y,
        offset_min: -0.5,
        offset_max: 1.0,
    });
    assert_eq!(slab.zone_index_at(at(9.0, 0.0, 9.0)), 1);
    assert_eq!(slab.zone_index_at(at(0.0, 1.5, 0.0)), 0);
    assert_eq!(slab.zone_index_at(at(0.0, -0.6, 0.0)), 0);

    // A tube about Z: base inside the bore and outside the wall.
    let tube = k(ZoneShape::CoaxialCylinder {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::Z,
        r_in: 0.5,
        r_out: 1.0,
    });
    assert_eq!(tube.zone_index_at(at(0.2, 0.0, 5.0)), 0);
    assert_eq!(tube.zone_index_at(at(0.0, 0.7, -5.0)), 1);
    assert_eq!(tube.zone_index_at(at(2.0, 0.0, 0.0)), 0);

    // A solid triangular prism about Z, apothem 1: the side normal at angle 0 is +X.
    let prism = k(ZoneShape::CoaxialPrism {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::Z,
        n_sides: 3,
        r_in: 0.0,
        r_out: 1.0,
        phase: 0.0,
    });
    assert_eq!(prism.zone_index_at(at(0.0, 0.0, 3.0)), 1);
    assert_eq!(prism.zone_index_at(at(0.9, 0.0, 0.0)), 1);
    assert_eq!(prism.zone_index_at(at(1.1, 0.0, 0.0)), 0);
    // Towards a corner (180 degrees) the prism reaches radius 2, so a point at 1.5 is inside.
    assert_eq!(prism.zone_index_at(at(-1.5, 0.0, 0.0)), 1);

    // A quarter wedge about Z from the reference direction (+X) towards +Y.
    let sector = k(ZoneShape::Sector {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::Z,
        angle_from: 0.0,
        angle_to: FRAC_PI_2,
    });
    assert_eq!(sector.zone_index_at(at(1.0, 1.0, 4.0)), 1);
    assert_eq!(sector.zone_index_at(at(-1.0, 1.0, 0.0)), 0);
    assert_eq!(sector.zone_index_at(at(1.0, -1.0, 0.0)), 0);
}

#[test]
fn later_zones_override_earlier_ones() {
    let z = build(
        vec![
            ZoneShape::HalfSpace {
                normal: DVec3::X,
                offset: 0.0,
            },
            ZoneShape::HalfSpace {
                normal: DVec3::X,
                offset: 1.0,
            },
        ],
        ZoneFrame::IDENTITY,
        0.0,
    );
    let k = ZoneKernel::new(&z);
    assert_eq!(k.zone_index_at(DVec3::new(-1.0, 0.0, 0.0)), 0);
    assert_eq!(k.zone_index_at(DVec3::new(0.5, 0.0, 0.0)), 1);
    assert_eq!(k.zone_index_at(DVec3::new(2.0, 0.0, 0.0)), 2);
}

#[test]
fn ametrine_half_space_splits_amethyst_and_citrine() {
    let z = ametrine_zoning();
    let k = ZoneKernel::new(&z);
    assert_eq!(k.zone_index_at(DVec3::new(-1.0, 0.3, 0.2)), 0, "amethyst");
    assert_eq!(k.zone_index_at(DVec3::new(1.0, -0.3, 2.0)), 1, "citrine");
    let k32 = ZoneKernelF32::new(&z).expect("no mesh shell");
    assert_eq!(k32.zone_index_at(Vec3::new(-1.0, 0.3, 0.2)), 0);
    assert_eq!(k32.zone_index_at(Vec3::new(1.0, -0.3, 2.0)), 1);
}

#[test]
fn soft_boundaries_pick_the_larger_blended_weight() {
    let z = build(
        vec![ZoneShape::HalfSpace {
            normal: DVec3::X,
            offset: 0.0,
        }],
        ZoneFrame::IDENTITY,
        0.2,
    );
    let k = ZoneKernel::new(&z);
    // Past the band on either side, and just inside it on either side of the plane.
    assert_eq!(k.zone_index_at(DVec3::new(0.5, 0.0, 0.0)), 1);
    assert_eq!(k.zone_index_at(DVec3::new(-0.5, 0.0, 0.0)), 0);
    assert_eq!(k.zone_index_at(DVec3::new(0.01, 0.0, 0.0)), 1);
    assert_eq!(k.zone_index_at(DVec3::new(-0.01, 0.0, 0.0)), 0);

    // Over a short segment the index is the zone with the most length, when it leads by 5 %.
    for (name, shapes) in analytic_shapes() {
        let z = build(shapes, test_frame(), 0.3);
        let kernel = ZoneKernel::new(&z);
        let mut rng = Rng(11);
        let mut checked = 0;
        for _ in 0..300 {
            let p = rng.point(2.0);
            let lengths = kernel.lengths(p, p + rng.direction() * 1.0e-5);
            let best = argmax(&lengths);
            let runner_up = lengths
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != best)
                .map(|(_, &l)| l)
                .fold(0.0, f64::max);
            if lengths[best] < 1.05 * runner_up {
                continue;
            }
            checked += 1;
            assert_eq!(kernel.zone_index_at(p), best, "{name}: {p:?} {lengths:?}");
        }
        assert!(checked >= 200, "{name}: only {checked} decisive samples");
    }
}

#[test]
fn mesh_cube_contains_by_crossing_parity() {
    let centre = DVec3::new(0.2, -0.1, 0.3);
    let z = build(vec![cube_shape(centre, 1.1)], ZoneFrame::IDENTITY, 0.0);
    let k = ZoneKernel::new(&z);
    assert_eq!(k.zone_index_at(centre), 1);
    assert_eq!(k.zone_index_at(centre + DVec3::new(1.0, 0.9, -1.0)), 1);
    assert_eq!(k.zone_index_at(centre + DVec3::new(1.3, 0.0, 0.0)), 0);
    assert_eq!(k.zone_index_at(centre + DVec3::new(0.0, -1.3, 0.0)), 0);
    assert_eq!(k.zone_index_at(DVec3::new(9.0, 9.0, 9.0)), 0);

    // A later analytic zone overrides the shell where they overlap.
    let z = build(
        vec![
            cube_shape(centre, 1.1),
            ZoneShape::CoaxialCylinder {
                axis_point: centre,
                axis_dir: DVec3::Z,
                r_in: 0.0,
                r_out: 0.5,
            },
        ],
        ZoneFrame::IDENTITY,
        0.0,
    );
    let k = ZoneKernel::new(&z);
    assert_eq!(k.zone_index_at(centre), 2);
    assert_eq!(k.zone_index_at(centre + DVec3::new(0.9, 0.0, 0.0)), 1);
    assert_eq!(k.zone_index_at(centre + DVec3::new(1.5, 0.0, 0.0)), 0);
}

#[test]
fn mesh_cube_index_agrees_with_lengths_under_a_frame() {
    let z = build(
        vec![cube_shape(DVec3::new(0.2, -0.1, 0.3), 1.1)],
        test_frame(),
        0.0,
    );
    let decisive = check_against_lengths("cube shell", &z, 400, 23);
    assert!(decisive >= 360, "only {decisive} decisive samples");
}

#[test]
fn f32_twin_matches_f64_away_from_boundaries() {
    for (name, shapes) in analytic_shapes() {
        for softness in [0.0, 0.3] {
            let z = build(shapes.clone(), test_frame(), softness);
            let k64 = ZoneKernel::new(&z);
            let k32 = ZoneKernelF32::new(&z).expect("no mesh shell");
            let mut rng = Rng(5);
            let mut differ = 0;
            for _ in 0..500 {
                let p = rng.point(2.0);
                let p32 = Vec3::new(
                    crate::cast::f64_to_f32(p.x),
                    crate::cast::f64_to_f32(p.y),
                    crate::cast::f64_to_f32(p.z),
                );
                if k64.zone_index_at(p) != k32.zone_index_at(p32) {
                    differ += 1;
                }
            }
            // Only points within f32 rounding of a boundary may differ.
            assert!(
                differ <= 5,
                "{name} softness {softness}: {differ} of 500 differ"
            );
        }
    }
}

#[test]
fn no_zones_is_the_base() {
    let z = ZonedAbsorption::new(absorb(0.1));
    let k = ZoneKernel::new(&z);
    assert_eq!(k.zone_index_at(DVec3::new(1.0, 2.0, 3.0)), 0);
    let k32 = ZoneKernelF32::new(&z).expect("no mesh shell");
    assert_eq!(k32.zone_index_at(Vec3::new(1.0, 2.0, 3.0)), 0);
}

/// The side normals of a prism zone are evaluated once, when the kernel is built, and held
/// in the zone table; the depth and span code reads that table instead of calling `cos` and `sin`
/// at every quadrature point. The table holds the `(cos, sin)` of `phase + 2 pi k / n` bit for
/// bit, one pair per side, and nothing for any other shape.
#[test]
fn a_prism_kernel_holds_its_side_normals_from_construction() {
    let phase = 0.37;
    for n_sides in [3_u32, 6] {
        let z = build(
            vec![ZoneShape::CoaxialPrism {
                axis_point: DVec3::ZERO,
                axis_dir: DVec3::Z,
                n_sides,
                r_in: 0.2,
                r_out: 1.1,
                phase,
            }],
            ZoneFrame::IDENTITY,
            0.15,
        );
        let kernel = ZoneKernel::new(&z);
        let held = kernel.side_normals_at(0);
        assert_eq!(held.len(), n_sides as usize);
        for (k, pair) in (0_u32..).zip(held) {
            let angle = phase + TAU * f64::from(k) / f64::from(n_sides);
            assert_eq!(*pair, [angle.cos(), angle.sin()], "side {k} of {n_sides}");
        }
    }
    let half = build(
        vec![ZoneShape::HalfSpace {
            normal: DVec3::X,
            offset: 0.0,
        }],
        ZoneFrame::IDENTITY,
        0.15,
    );
    assert_eq!(ZoneKernel::new(&half).side_normals_at(0), [[0.0; 2]; 0]);
}
