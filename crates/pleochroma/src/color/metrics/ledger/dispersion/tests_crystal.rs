//! The spread of a leaf of a birefringent stone and of a concave one, and the re-trace at
//! the figure wavelength against the chain.

use glam::{DVec3, Vec3};

use super::{
    super::{
        chain::{CellBuffers, trace_cell},
        crystal::{CrystalRay, combine_hit, solve_hit},
    },
    tests::{
        BOTTOM, TABLE, WALL_LEFT, aimed, degrees, exits, leaf_where, prepare, same_direction,
        spread, wedge,
    },
    *,
};
use crate::{
    color::metrics::{
        FinishedStone, PoseFrame, ledger::test_stones::plate, silhouette_half_extent, view_cell_ray,
    },
    geometry::{
        cuts::StandardGemCuts,
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{
        dispersion::DispersionModel,
        materials::GemMaterial,
        raytracer::{FacetFinish, camera::FACE_UP_PITCH},
    },
};

use PathEvent::{Passes, Reflects};

/// The surface of the dimple of the plate: the one after its six planes.
const DIMPLE: u16 = 6;

fn quartz(c_axis: Vec3) -> GemMaterial {
    let mut material = GemMaterial::by_name("Quartz").expect("a built-in material");
    material.c_axis = c_axis;
    material
}

/// The difference in degrees of `asin(n sin 30)` for the two indices.
fn wedge_spread(blue: f64, red: f64) -> f64 {
    (blue * 0.5).asin().to_degrees() - (red * 0.5).asin().to_degrees()
}

fn carved<'a>(
    planes: &'a [GpuFacetPlane],
    tools: &'a [ToolPrimitive],
    finishes: &'a [FacetFinish],
    material: &GemMaterial,
) -> PreparedEval<'a> {
    PreparedEval::new_finished(
        FinishedStone::new(StoneGeometry { planes, tools }, finishes),
        material,
    )
    .expect("planes")
}

/// Fails when the crystal of one wavelength is used for both, or the ray with the number 1 is
/// followed by the index of the other mode.
///
/// The optic axis lies along the edge of the wedge, so for light in the `xy` plane the
/// extraordinary wave has the index `n_e` in every direction and no walk-off. The curves are
/// `n_o = 1.53 + 0.0045 / lambda^2` and `n_e = 1.56 + 0.012 / lambda^2`: 1.628027 at 420 nm
/// and 1.591217 at 620 nm for `n_e`.
#[test]
fn a_birefringent_leaf_is_retraced_with_the_crystal_of_each_wavelength() {
    let planes = wedge(30.0);
    let mut material = quartz(Vec3::Z);
    material.dispersion = DispersionModel::Cauchy {
        a: 1.53,
        b: 0.0045,
        c: 0.0,
    };
    material.uniaxial_extraordinary_dispersion = Some(DispersionModel::Cauchy {
        a: 1.56,
        b: 0.012,
        c: 0.0,
    });
    let eval = prepare(&planes, &material);
    let ray = aimed(Vec3::new(0.0, 1.0, 0.125), 0.0);
    let (leaf, path) = leaf_where(&eval, ray, |leaf, events| {
        leaf.ray == 1 && !leaf.guest && events == [(TABLE, Passes), (BOTTOM, Passes)]
    });
    let expected = wedge_spread(1.628_027_2, 1.591_217_5);
    let ordinary = wedge_spread(1.555_510_2, 1.541_706_6);
    assert!(expected - ordinary > 0.5, "{expected} {ordinary}");
    degrees(spread(&eval, ray, &leaf, &path), expected);

    // Unrecoverable identity: the entry starts the rays 0 and 1 and no other.
    let lost = Leaf { ray: 2, ..leaf };
    assert_eq!(spread(&eval, ray, &lost, &path), None);
}

/// Fails when the two rays of a wedge are not spread by their own index each.
#[test]
fn a_uniaxial_prism_spreads_each_ray_by_its_own_index() {
    let planes = wedge(30.0);
    let material = quartz(Vec3::Z);
    let eval = prepare(&planes, &material);
    let ray = aimed(Vec3::new(0.0, 1.0, 0.125), 0.0);
    let ordinary = [420.0, 620.0].map(|nm| material.dispersion.evaluate(nm));
    let extraordinary = [
        material.extraordinary_index_at(420.0, ordinary[0]),
        material.extraordinary_index_at(620.0, ordinary[1]),
    ];
    let expected =
        [ordinary, extraordinary].map(|[blue, red]| wedge_spread(f64::from(blue), f64::from(red)));
    assert!((expected[0] - expected[1]).abs() > 5.0e-3, "{expected:?}");
    for (number, expected) in (0_u8..).zip(expected) {
        let (leaf, path) = leaf_where(&eval, ray, |leaf, events| {
            leaf.ray == number && !leaf.guest && events == [(TABLE, Passes), (BOTTOM, Passes)]
        });
        degrees(spread(&eval, ray, &leaf, &path), expected);
    }
}

/// The step of a hit at which the solver has no wave of the host's own mode in the crystal,
/// so that host and guest change roles.
fn own_channel_closed(
    next: &NextRay,
    hit: &HitRecord,
    crystal: BoundaryCrystal,
    frosted: Option<FrostedEvent>,
) -> CrystalStep {
    let CrystalRay::Mode { second, .. } = next.ray else {
        return crystal_from_inside(next, hit, crystal, frosted);
    };
    let mut answers = solve_hit(&next.ray, hit, crystal);
    if let Some(host) = answers.host.as_mut() {
        host.channels[if second { 2 } else { 1 }] = None;
    }
    combine_hit(&next.ray, next.split_available, &answers)
}

/// The step of a hit at which the solver has no answer.
fn no_answer(
    next: &NextRay,
    hit: &HitRecord,
    crystal: BoundaryCrystal,
    _: Option<FrostedEvent>,
) -> CrystalStep {
    let mut answers = solve_hit(&next.ray, hit, crystal);
    (answers.host, answers.guest) = (None, None);
    combine_hit(&next.ray, next.split_available, &answers)
}

/// Fails when a change of roles at one wavelength alone unpairs a leaf or is not followed, or
/// a solve without an answer is paired.
///
/// No flat surface of these materials closes a mode's own channel, so both cases are forced
/// by handing the chain's bookkeeping an altered answer of the solver.
#[test]
fn a_role_change_stays_paired_and_a_failed_solve_does_not() {
    let planes = wedge(45.0);
    let eval = prepare(&planes, &quartz(Vec3::new(0.3, 0.5, 0.8).normalize()));
    let ray = aimed(Vec3::new(0.0, 1.0, 0.125), 0.0);
    let (leaf, path) = leaf_where(&eval, ray, |leaf, events| {
        let through = [(TABLE, Passes), (BOTTOM, Reflects), (WALL_LEFT, Passes)];
        leaf.ray == 1 && !leaf.guest && events == through
    });
    let honest = Replay::new(eval.stone(), &eval, ray, leaf.ray, &path).expect("on the stone");
    let [blue, red] = eval.fire_optics();
    let unchanged = honest.host_exit(blue, 0).expect("paired at 420 nm");
    assert!(honest.host_exit(red, 0).is_some());

    let swapped = Replay {
        inside_step: own_channel_closed,
        ..honest
    };
    let other = swapped
        .host_exit(blue, 0)
        .expect("a change of roles is followed");
    let apart = separation_deg(unchanged, other);
    assert!(apart > 1.0e-2, "the ray went on in the other mode: {apart}");

    let failed = Replay {
        inside_step: no_answer,
        ..honest
    };
    assert!(failed.host_exit(blue, 0).is_none());
}

/// Fails when a guest leaf is given another spread than the host leaf of its hit: the leaf of
/// the same ray with the same path.
#[test]
fn a_guest_leaf_takes_the_spread_of_its_host() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&planes, &quartz(Vec3::new(0.3, 0.5, 0.8).normalize()));
    let frame = PoseFrame::of(0.0, FACE_UP_PITCH);
    let half = silhouette_half_extent(eval.outline(), frame);
    let radius = eval.outline().radius();
    let mut buffers = CellBuffers::new(false);
    let (mut paired, mut apart) = (0, 0);
    for j in 0..24 {
        for i in 0..24 {
            let ray = view_cell_ray(frame, half, radius, 24, i, j, false).expect("a cell");
            trace_cell(&eval, ray, &mut buffers);
            for guest in buffers.leaves.iter().filter(|leaf| leaf.guest) {
                let Some(host) = buffers.leaves.iter().find(|host| {
                    !host.guest
                        && (host.ray, host.path_start, host.path_len)
                            == (guest.ray, guest.path_start, guest.path_len)
                }) else {
                    continue;
                };
                let start = usize::from(guest.path_start);
                let path = &buffers.facets[start..start + usize::from(guest.path_len)];
                let of_host = spread(&eval, ray, host, path);
                let of_guest = spread(&eval, ray, guest, path);
                assert_eq!(of_guest.map(f32::to_bits), of_host.map(f32::to_bits));
                paired += u32::from(of_guest.is_some());
                apart += u32::from(separation_deg(host.dir, guest.dir) > 1.0e-2);
            }
        }
    }
    assert!(paired > 0 && apart > 0, "{paired} {apart}");
}

/// The plate with a ball of radius 0.6 centered in its table.
fn dimpled() -> (Vec<GpuFacetPlane>, [ToolPrimitive; 1]) {
    let tools = [ToolPrimitive::ball(Vec3::new(0.0, 0.5, 0.0), 0.6)];
    (plate(1.5).planes, tools)
}

/// The cell ray that meets the dimple 50 degrees from its lowest point.
fn rim_ray() -> Ray {
    Ray {
        origin: Vec3::new(0.6 * 50.0_f32.to_radians().sin(), 5.0, 0.0),
        dir: Vec3::NEG_Y,
    }
}

/// Fails when a re-entered branch is replayed with another event than its path names at one
/// of its five surfaces, or at one index for both wavelengths.
///
/// The light is reflected off the dimple along `r = (-sin 100, cos 100)`, meets it again
/// where the normal into the cavity is `(1/2, sqrt(3)/2)`, at 50 degrees, and enters along
/// `d = r / n + (cos 50 / n - cos t) normal` with `sin t = sin 50 / n`. It is reflected at
/// the bottom and at the table, which restores `d`, and leaves the wall `-x` with the sine
/// `n |d_y|` below `-x`. The test library has no design with a concave tier.
#[test]
fn a_reentered_branch_is_retraced_through_its_passages() {
    let (planes, tools) = dimpled();
    let mut material = GemMaterial::new_custom("prism", 1.544, 0.0, 0.0, [0.0; 3]);
    material.dispersion = DispersionModel::Cauchy {
        a: 1.5139,
        b: 0.010_45,
        c: 0.0,
    };
    let eval = carved(&planes, &tools, &[], &material);
    let ray = rim_ray();
    let expected_path = [
        (DIMPLE, Reflects),
        (DIMPLE, Passes),
        (1, Reflects),
        (0, Reflects),
        (3, Passes),
    ];
    let (leaf, path) = leaf_where(&eval, ray, |_, events| events == expected_path);

    let (sin, cos) = 100.0_f64.to_radians().sin_cos();
    let reflected = DVec3::new(-sin, cos, 0.0);
    let normal = DVec3::new(0.5, 3.0_f64.sqrt() * 0.5, 0.0);
    let (sin_50, cos_50) = 50.0_f64.to_radians().sin_cos();
    let angles = [420.0_f64, 620.0].map(|nm| {
        let um = nm * 1.0e-3;
        let n = 1.5139 + 0.010_45 / (um * um);
        let square = (sin_50 / n).powi(2);
        let cos_t = (1.0 - square).sqrt();
        let inside = reflected / n + normal * (cos_50 / n - cos_t);
        (n * inside.y.abs()).asin()
    });
    for (dir, angle) in exits(&eval, ray, &leaf, &path).into_iter().zip(angles) {
        let expected = DVec3::new(-angle.cos(), -angle.sin(), 0.0).as_vec3();
        same_direction(dir, expected, "exit");
    }
    let expected = (angles[0] - angles[1]).to_degrees();
    assert!(expected > 0.5, "{expected}");
    degrees(spread(&eval, ray, &leaf, &path), expected);
}

/// Fails when light that would meet a concave stone again is taken for light that left, or
/// the glare of two reflections is not exactly without spread.
#[test]
fn a_leaf_that_would_meet_the_stone_again_is_unpaired() {
    let (planes, tools) = dimpled();
    let material = GemMaterial::new_custom("glass", 1.544, 0.013, 0.0, [0.0; 3]);
    let eval = carved(&planes, &tools, &[], &material);
    let ray = rim_ray();
    let twice = [(DIMPLE, Reflects); 2];
    let (leaf, path) = leaf_where(&eval, ray, |_, events| events == twice);
    let glare = spread(&eval, ray, &leaf, &path).map(f32::to_bits);
    assert_eq!(glare, Some(0.0_f32.to_bits()));
    // After one reflection the light is on its way to the dimple again.
    assert_eq!(spread(&eval, ray, &leaf, &path[..1]), None);
}

/// A stone of the comparison: its name, planes, tools and finishes.
type Stone<'a> = (
    &'a str,
    &'a [GpuFacetPlane],
    &'a [ToolPrimitive],
    &'a [FacetFinish],
);

/// What [`replay_preserves_eligibility`] has seen.
#[derive(Debug, Default)]
struct Seen {
    leaves: u32,
    reentered: u32,
    second_rays: u32,
    guests: u32,
}

/// Re-traces every leaf of the face-up view of `eval` at the figure wavelength.
fn replay_every_leaf(eval: &PreparedEval<'_>, name: &str, seen: &mut Seen) {
    let frame = PoseFrame::of(0.0, FACE_UP_PITCH);
    let half = silhouette_half_extent(eval.outline(), frame);
    let radius = eval.outline().radius();
    let figure = eval.figure_optics();
    let bits = |dir: Vec3| dir.to_array().map(f32::to_bits);
    let mut buffers = CellBuffers::new(false);
    for j in 0..32 {
        for i in 0..32 {
            let ray = view_cell_ray(frame, half, radius, 32, i, j, false).expect("a cell");
            trace_cell(eval, ray, &mut buffers);
            for leaf in &buffers.leaves {
                let start = usize::from(leaf.path_start);
                let path = &buffers.facets[start..start + usize::from(leaf.path_len)];
                let replay = Replay::new(eval.stone(), eval, ray, leaf.ray, path)
                    .expect("the ray meets the stone");
                let found = replay
                    .guest_branches(figure, leaf)
                    .and_then(|branches| replay.retrace(figure, branches))
                    .and_then(|exits| if leaf.guest { exits.guest } else { exits.host });
                assert_eq!(
                    found.map(bits),
                    Some(bits(leaf.dir)),
                    "{name}, cell ({i}, {j}), {leaf:?}, {:?}",
                    path_events(path).collect::<Vec<_>>()
                );
                seen.leaves += 1;
                seen.reentered += u32::from(replay.passages_out_before_the_end() > 0);
                seen.second_rays += u32::from(leaf.ray == 1);
                seen.guests += u32::from(leaf.guest);
            }
        }
    }
}

/// Fails when the re-trace drifts from the chain anywhere: another surface, event, step,
/// restart offset, frosted draw, ray number or branch, on convex, concave, frosted and
/// birefringent stones.
///
/// At the figure wavelength the path of every leaf has to give the leaf's own direction,
/// bit for bit.
#[test]
fn replay_preserves_eligibility() {
    let brilliant = StandardGemCuts::standard_round_brilliant();
    let rough: Vec<_> = (0..brilliant.len())
        .map(|at| {
            if at % 3 == 0 {
                FacetFinish::Frosted
            } else {
                FacetFinish::Polished
            }
        })
        .collect();
    let (plate_planes, plate_tools) = dimpled();
    let materials = [
        GemMaterial::diamond(),
        quartz(Vec3::new(0.3, 0.5, 0.8).normalize()),
        GemMaterial::by_name("Peridot").expect("a built-in material"),
    ];
    let mut seen = Seen::default();
    for material in &materials {
        let stones: [Stone<'_>; 3] = [
            ("brilliant", &brilliant, &[], &[]),
            ("frosted brilliant", &brilliant, &[], &rough),
            ("dimpled plate", &plate_planes, &plate_tools, &[]),
        ];
        for (name, planes, tools, finishes) in stones {
            let eval = carved(planes, tools, finishes, material);
            replay_every_leaf(&eval, &format!("{name}, {}", material.name), &mut seen);
        }
    }
    assert!(seen.leaves > 5000, "{seen:?}");
    assert!(seen.reentered > 0, "{seen:?}");
    assert!(seen.second_rays > 0 && seen.guests > 0, "{seen:?}");
}
