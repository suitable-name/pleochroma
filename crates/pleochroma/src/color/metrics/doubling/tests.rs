//! The Doubling figure read from a pose's ledger.

use glam::Vec3;
use pleochroma_vault::test_designs::TestDesign;

use super::DoublingSink;
use crate::{
    color::metrics::{
        FACE_GRID, STANDARD_HEAD_DEG,
        ledger::{
            Head, Leaf, LeafKind, LeafLight, LeafSource, LedgerSink, PoseFrame, Sky,
            test_stones::{library, plate, roof},
            trace_pose, trace_pose_ledger, view_cell_ray,
        },
        prepared::PreparedEval,
    },
    geometry::{
        cuts::StandardGemCuts,
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{materials::GemMaterial, raytracer::camera::FACE_UP_PITCH},
};

/// A lighting that lights every direction, the back included.
struct EveryDirection;

impl LeafSource for EveryDirection {
    fn light_of(&self, _leaf: &Leaf, _axis: Vec3, _eye: Vec3, _head: Head) -> LeafLight {
        LeafLight {
            open: 1.0,
            seen: 1.0,
        }
    }

    fn splits_into_shares(&self) -> bool {
        false
    }

    fn at_most_one(&self) -> bool {
        true
    }
}

/// Quartz (uniaxial) with its optic axis along `c_axis`.
fn quartz(c_axis: Vec3) -> GemMaterial {
    let mut material = GemMaterial::by_name("Quartz").expect("a built-in material");
    material.c_axis = c_axis;
    material
}

fn prepare<'a>(planes: &'a [GpuFacetPlane], material: &GemMaterial) -> PreparedEval<'a> {
    PreparedEval::new(StoneGeometry::planes_only(planes), material).expect("planes")
}

fn eye_of(yaw: f32, pitch: f32) -> Vec3 {
    (-PoseFrame::of(yaw, pitch).forward).as_vec3()
}

/// The sink after the pose at `pitch`.
fn traced<S: LeafSource>(
    eval: &PreparedEval<'_>,
    pitch: f32,
    sky: S,
    head: Head,
) -> DoublingSink<S> {
    let mut sink = DoublingSink::new(sky, head, eye_of(0.0, pitch));
    trace_pose(eval, 0.0, pitch, FACE_GRID, Some(1), &mut sink).expect("traced");
    sink
}

/// A host leaf of ray `ray` through facet 0, `degrees` from `+y` in the x-y plane.
fn host(ray: u8, degrees: f64, weight: f32, exit_cos: f32) -> Leaf {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Leaf {
        dir: glam::DVec3::new(sin, cos, 0.0).as_vec3(),
        weight,
        exit_cos,
        len: 1.0,
        exit_facet: 0,
        reflections: 0,
        kind: LeafKind::Refracted,
        down_facing: false,
        ray,
        guest: false,
        unsplit: false,
        path_start: 0,
        path_len: 0,
    }
}

/// Two hosts that leave `arcmin` apart from `degrees`.
fn pair(degrees: f64, arcmin: f64, weight: f32, cosines: [f32; 2]) -> [Leaf; 2] {
    [
        host(0, degrees, weight, cosines[0]),
        host(1, degrees + arcmin / 60.0, weight, cosines[1]),
    ]
}

/// The sink after one cell per entry of `cells`.
fn summed<S: LeafSource>(sky: S, head: Head, eye: Vec3, cells: &[&[Leaf]]) -> DoublingSink<S> {
    let mut sink = DoublingSink::new(sky, head, eye);
    for (i, leaves) in (0_u16..).zip(cells) {
        sink.cell(i, 0, leaves, &[], &[], 0.0);
    }
    sink
}

fn near(got: f32, expected: f64) {
    assert!(
        (f64::from(got) - expected).abs() < 1e-3,
        "{got} against {expected}"
    );
}

/// Fails when the pairs are not weighted by both transmitted shares and both exit cosines, a
/// pair that cannot be seen counts, or the light's strength changes the mean.
///
/// The pairs are 6 and 18 arc-minutes apart with the cosine products 0.25 and 0.75. Equal
/// shares: `(6 x 0.25 + 18 x 0.75) / 1 = 15`. Shares 0.5, 0.5 and 0.25, 0.25: the weights are
/// 4/64 and 3/64, the mean `(6 x 4 + 18 x 3) / 7 = 78/7`.
#[test]
fn the_pairs_are_weighted_by_transmission_and_exit_cosine() {
    let even = |cells: &[&[Leaf]]| summed(Sky::even_dome(), Head::none(), Vec3::Y, cells).finish();
    let equal_first = pair(30.0, 6.0, 0.5, [0.5, 0.5]);
    let equal_second = pair(50.0, 18.0, 0.5, [1.0, 0.75]);
    near(even(&[&equal_first, &equal_second]), 15.0);

    let first = pair(30.0, 6.0, 0.5, [0.5, 0.5]);
    let second = pair(50.0, 18.0, 0.25, [1.0, 0.75]);
    near(even(&[&first, &second]), 78.0 / 7.0);

    // A pair through two facets adds nothing.
    let mut ineligible = pair(40.0, 90.0, 0.5, [1.0, 1.0]);
    ineligible[1].exit_facet = 1;
    near(even(&[&first, &ineligible, &second]), 78.0 / 7.0);

    // One member of the first pair leaves through the back.
    let mut obscured = first;
    obscured[1].down_facing = true;
    near(even(&[&obscured, &second]), 18.0);

    // The head blocks the first pair: the eye is at 30 degrees, the second pair 20 degrees off.
    let eye = host(0, 30.0, 1.0, 1.0).dir;
    let blocked = summed(Sky::even_dome(), Head::hard(10.0), eye, &[&first, &second]);
    near(blocked.finish(), 18.0);

    // Other strengths of light on the same pairs.
    for sky in [Sky::fading_dome(), Sky::mid_dome()] {
        let sink = summed(sky, Head::none(), Vec3::Y, &[&first, &second]);
        near(sink.finish(), 78.0 / 7.0);
    }
}

/// Fails when a cell without two host leaves of distinct rays through one facet, both lit,
/// makes a pair.
#[test]
fn a_pair_needs_a_lit_host_leaf_of_both_rays_through_one_facet() {
    let [first, second] = pair(30.0, 6.0, 0.5, [1.0, 1.0]);
    let weight_of = |cell: &[Leaf]| summed(Sky::even_dome(), Head::none(), Vec3::Y, &[cell]).weight;
    assert!(weight_of(&[first, second]) > 0.0);

    let guest = Leaf {
        guest: true,
        ..second
    };
    let glare = Leaf {
        kind: LeafKind::Glare,
        ..second
    };
    let elsewhere = Leaf {
        exit_facet: 1,
        ..second
    };
    let blocked = Leaf {
        down_facing: true,
        ..second
    };
    let unsplit = Leaf { ray: 0, ..second };
    for (name, cell) in [
        ("no second ray", vec![first]),
        ("guest only", vec![first, guest]),
        ("glare", vec![first, glare]),
        ("another facet", vec![first, elsewhere]),
        ("blocked", vec![first, blocked]),
        ("one ray", vec![first, unsplit]),
    ] {
        assert_eq!(weight_of(&cell).to_bits(), 0, "{name}");
    }

    // The largest host is chosen before the light is asked: no weaker one steps in.
    let strong_blocked = Leaf {
        weight: 0.75,
        ..blocked
    };
    assert_eq!(weight_of(&[first, second, strong_blocked]).to_bits(), 0);

    // On a tie the first leaf in trace order is the host.
    let later = host(1, 30.3, 0.5, 1.0);
    let tied = summed(
        Sky::even_dome(),
        Head::none(),
        Vec3::Y,
        &[&[first, second, later]],
    );
    near(tied.finish(), 6.0);
}

/// Fails when the host of ray 0 that left before the cell's light split makes a pair
/// with a host of ray 1, which did not exist where it left, or a weaker leaf takes its place.
#[test]
fn an_unsplit_host_of_ray_zero_has_no_pair() {
    let [first, second] = pair(30.0, 6.0, 0.5, [1.0, 1.0]);
    let early = Leaf {
        unsplit: true,
        ..first
    };
    let weaker = Leaf {
        weight: 0.25,
        ..first
    };
    let weight_of = |cell: &[Leaf]| summed(Sky::even_dome(), Head::none(), Vec3::Y, &[cell]).weight;
    assert!(weight_of(&[first, second]) > 0.0);
    assert_eq!(weight_of(&[early, second]).to_bits(), 0);
    assert_eq!(weight_of(&[early, weaker, second]).to_bits(), 0);
}

/// Fails when a cell that holds a number that is not finite makes a pair.
#[test]
fn a_cell_that_is_not_finite_has_no_pair() {
    let [first, second] = pair(30.0, 6.0, 0.5, [1.0, 1.0]);
    let broken = Leaf {
        weight: f32::NAN,
        ..second
    };
    let sink = summed(
        Sky::even_dome(),
        Head::none(),
        Vec3::Y,
        &[&[first, second, broken]],
    );
    assert_eq!(sink.weight.to_bits(), 0);
    assert_eq!(sink.finish().to_bits(), 0);
}

/// Fails when an isotropic stone reads any doubling.
#[test]
fn doubling_is_zero_for_an_isotropic_stone() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&planes, &GemMaterial::diamond());
    let sink = traced(
        &eval,
        FACE_UP_PITCH,
        Sky::standard(),
        Head::soft(STANDARD_HEAD_DEG),
    );
    assert_eq!(sink.weight.to_bits(), 0);
    assert_eq!(sink.finish().to_bits(), 0);
}

/// Fails when a plate seen along its optic axis doubles.
///
/// At the rating's pose the light is one coherent ray, without a pair. Tilted by 1e-4 it is
/// two single-mode rays, which leave a plane parallel plate in the direction they came from.
/// The bottom facet is the back, so the pairs are counted under a light on every side.
#[test]
fn a_plate_seen_along_its_optic_axis_does_not_double() {
    let stone = plate(1.5);
    let eval = prepare(&stone.planes, &quartz(Vec3::Y));
    let coherent = traced(&eval, FACE_UP_PITCH, EveryDirection, Head::none());
    assert_eq!(coherent.weight.to_bits(), 0);
    assert_eq!(coherent.finish().to_bits(), 0);

    let split = traced(&eval, FACE_UP_PITCH - 1e-4, EveryDirection, Head::none());
    assert!(split.weight > 0.0, "the tilted plate has pairs");
    assert!(split.finish() < 0.01, "{}", split.finish());
}

/// Fails when two directions that differ by rounding alone read as two images.
#[test]
fn two_rays_on_one_path_do_not_double() {
    let diagonal = Vec3::new(0.5, std::f32::consts::FRAC_1_SQRT_2, 0.5);
    let adjacent = Vec3::new(0.5, std::f32::consts::FRAC_1_SQRT_2.next_up(), 0.5);
    let first = Leaf {
        dir: diagonal,
        ..host(0, 0.0, 0.5, 1.0)
    };
    let second = Leaf {
        dir: adjacent,
        ..host(1, 0.0, 0.5, 1.0)
    };
    let sink = summed(EveryDirection, Head::none(), Vec3::Y, &[&[first, second]]);
    assert!(sink.weight > 0.0);
    assert!(sink.finish() < 0.001, "{}", sink.finish());
}

/// Fails when a stone seen along its optic axis reads no doubling although its rays split at
/// the pavilion.
#[test]
fn a_stone_seen_along_its_optic_axis_doubles_after_its_first_reflection() {
    let Some(planes) = library(TestDesign::ForFun) else {
        return;
    };
    let eval = prepare(&planes, &quartz(Vec3::Y));
    let sink = traced(
        &eval,
        FACE_UP_PITCH,
        Sky::standard(),
        Head::soft(STANDARD_HEAD_DEG),
    );
    assert!(sink.finish() > 0.0, "{}", sink.finish());
}

/// The extraordinary wave along `a * tangent + b * inward` with the tangential part `a` given:
/// the wave `k` in the x-y plane with `k.x^2 / x_index^2 + k.y^2 / y_index^2 = 1`.
fn reflected_wave(
    a: f64,
    [tangent, inward]: [glam::DVec2; 2],
    [x_index, y_index]: [f64; 2],
) -> glam::DVec2 {
    let scale = glam::DVec2::new(x_index, y_index).recip();
    let (t, m) = (tangent * scale, inward * scale);
    let (square, half) = (m.dot(m), a * t.dot(m));
    let rest = (a * a).mul_add(t.dot(t), -1.0);
    let b = (half.mul_add(half, -(square * rest)).sqrt() - half) / square;
    a * tangent + b * inward
}

/// How far from straight up the extraordinary ray leaves the Roof, in arc-minutes, after going
/// straight down and round its two 45 degree slopes; `indices` are the ones it has along a
/// wave across y and across x.
fn turned_aside_by_the_roof(indices: [f64; 2]) -> f64 {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let (down, up) = (glam::DVec2::new(s, -s), glam::DVec2::new(s, s));
    let first = reflected_wave(indices[1] * s, [down, up], indices);
    let second = reflected_wave(first.dot(up), [up, glam::DVec2::new(-s, s)], indices);
    second.x.abs().asin().to_degrees() * 60.0
}

/// Fails when Doubling does not follow the optic axis as the two rays do.
///
/// The Roof sends light that comes straight down once across the stone along x and straight up
/// again. The ordinary ray keeps its index and leaves where it came from. The extraordinary
/// ray is turned aside wherever its index changes from one stretch to the next: with the axis
/// along y or along x it has `n_o` on some stretches and `n_e` on the others, with the axis
/// along the ridge it has `n_e` on all of them and leaves beside the ordinary one. The wave of
/// index `n(k)` across the axis has `n_e`, the wave along it `n_o`.
#[test]
fn doubling_follows_the_axis_through_the_roof() {
    let planes = roof(1.77).planes;
    let sapphire = |c_axis: Vec3| {
        let mut material = GemMaterial::sapphire();
        material.c_axis = c_axis;
        material
    };
    let read = |c_axis: Vec3| {
        let eval = prepare(&planes, &sapphire(c_axis));
        let sink = traced(&eval, FACE_UP_PITCH, EveryDirection, Head::none());
        assert!(sink.weight > 0.0, "{c_axis}");
        f64::from(sink.finish())
    };
    let material = sapphire(Vec3::Y);
    let n_o = material.dispersion.evaluate(589.3);
    let [n_o, n_e] = [n_o, material.extraordinary_index_at(589.3, n_o)].map(f64::from);
    for (c_axis, indices) in [(Vec3::Y, [n_e, n_o]), (Vec3::X, [n_o, n_e])] {
        let expected = turned_aside_by_the_roof(indices);
        assert!(expected > 50.0, "{expected}");
        let got = read(c_axis);
        assert!(
            (got - expected).abs() < 0.01 * expected,
            "{c_axis}: {got} against {expected}"
        );
    }
    let along_the_ridge = read(Vec3::Z);
    assert!(along_the_ridge < 0.01, "{along_the_ridge}");
}

/// The radius of the groove of [`grooved`], its axis along z at the height -0.9: it reaches
/// 0.3 below the table of the Plate and is 0.447 wide on either side at the bottom.
const GROOVE_RADIUS: f64 = 0.6;

fn grooved() -> [ToolPrimitive; 1] {
    [ToolPrimitive::cylinder(
        Vec3::new(0.0, -0.9, 0.0),
        Vec3::Z,
        0.6,
        10.0,
    )]
}

/// Fails when a pair on a curved exit is not weighted by the cosines at its own normals.
///
/// Quartz with its axis along the groove, seen table-up: the light goes straight down to the
/// groove, where the normal is tilted by `asin(x / r)` against it. The axis is across every
/// plane of incidence, so each mode refracts by Snell's law with its own index: the
/// ordinary ray (ray 0) with `n_o`, the extraordinary one with `n_e`. Each leaves at
/// `asin(n x / r)` from the normal, so the two are `asin(n_e x / r) - asin(n_o x / r)` apart.
/// The shares are the leaves' own.
#[test]
fn the_pairs_of_a_curved_exit_use_the_normals_there() {
    let planes = plate(1.5).planes;
    let tools = grooved();
    let material = quartz(Vec3::Z);
    let eval = PreparedEval::new(
        StoneGeometry {
            planes: &planes,
            tools: &tools,
        },
        &material,
    )
    .expect("planes");
    let n_o = material.dispersion.evaluate(589.3);
    let indices = [n_o, material.extraordinary_index_at(589.3, n_o)].map(f64::from);
    let ledger = trace_pose_ledger(&eval, 0.0, FACE_UP_PITCH, 48, Some(1), false).expect("traced");
    let frame = PoseFrame::of(0.0, FACE_UP_PITCH);

    let mut sink = DoublingSink::new(EveryDirection, Head::none(), Vec3::Y);
    let (mut expected, mut total, mut cells) = (0.0, 0.0, 0);
    let row: u16 = 24;
    for i in 0..48_u16 {
        let ray =
            view_cell_ray(frame, ledger.half, ledger.radius, 48, i, row, false).expect("a cell");
        let slope = f64::from(ray.origin.x).abs() / GROOVE_RADIUS;
        if slope >= 0.5 {
            continue;
        }
        let cell = &ledger.cells[usize::from(row) * 48 + usize::from(i)];
        let leaves = ledger.leaves_of(cell);
        // The direct passage: through the table and out of the groove, surface 6.
        let [o, e] = [0_u8, 1].map(|number| {
            leaves
                .iter()
                .find(|leaf| leaf.ray == number && leaf.exit_facet == 6 && leaf.path_len == 2)
                .expect("both rays pass")
        });
        let cosines = indices.map(|n| {
            let refracted = n * slope;
            ((1.0 - refracted) * (1.0 + refracted)).sqrt()
        });
        for (leaf, cosine) in [o, e].into_iter().zip(cosines) {
            assert!(
                (f64::from(leaf.exit_cos) - cosine).abs() < 1e-5,
                "cell {i}: {} against {cosine}",
                leaf.exit_cos
            );
        }
        let apart = (indices[1] * slope).asin() - (indices[0] * slope).asin();
        let weight = f64::from(o.weight) * f64::from(e.weight) * cosines[0] * cosines[1];
        let weighted = apart.to_degrees() * 60.0 * weight;
        expected += weighted;
        total += weight;
        cells += 1;
        sink.cell(i, row, leaves, &[], &[], cell.unresolved);
    }
    // The cell centres at x = -0.253, -0.084, 0.084 and 0.253.
    assert_eq!(cells, 4);
    let expected = expected / total;
    assert!(expected > 1.0, "{expected}");
    assert!(
        (f64::from(sink.finish()) - expected).abs() < 0.02,
        "{} against {expected}",
        sink.finish()
    );
}

/// Fails when a kept ledger does not double as the trace itself does.
#[test]
fn a_replayed_ledger_doubles_as_the_trace_does() {
    let planes = plate(1.5).planes;
    let tools = grooved();
    let quartz = quartz(Vec3::Z);
    let eval = PreparedEval::new(
        StoneGeometry {
            planes: &planes,
            tools: &tools,
        },
        &quartz,
    )
    .expect("planes");
    let fresh = traced(&eval, FACE_UP_PITCH, EveryDirection, Head::none());
    let ledger =
        trace_pose_ledger(&eval, 0.0, FACE_UP_PITCH, FACE_GRID, Some(1), false).expect("traced");
    let mut replayed = DoublingSink::new(EveryDirection, Head::none(), ledger.eye);
    ledger.replay(&mut replayed);
    assert!(fresh.finish() > 0.0);
    assert_eq!(fresh.finish().to_bits(), replayed.finish().to_bits());
    assert_eq!(fresh.weight.to_bits(), replayed.weight.to_bits());
}
