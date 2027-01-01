//! The spread of a leaf against Snell's law worked out here, in `f64`, at the indices of the
//! dispersion curve written here: a wedge, a plate and a rough facet.
//!
//! The wedge has a horizontal table over a bottom facet tilted about `z`, between vertical
//! walls. Angles are measured from `-y` towards `+x`.

use glam::{DVec3, Vec3};

use super::{
    super::chain::{CellBuffers, trace_cell},
    *,
};
use crate::{
    color::metrics::{FinishedStone, frosted::frosted_from_inside, ledger::test_stones::plate},
    geometry::{plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{dispersion::DispersionModel, materials::GemMaterial, raytracer::FacetFinish},
};

use PathEvent::{Passes, Reflects};

/// The surfaces of the wedge, in the order of [`wedge`].
pub(super) const TABLE: u16 = 0;
pub(super) const BOTTOM: u16 = 1;
pub(super) const WALL_LEFT: u16 = 3;

/// The curve of [`prism`]: `n = A + B / lambda^2` with `lambda` in micrometers. It gives
/// 1.5731 at 420 nm, 1.5440 at 589.3 nm and 1.5411 at 620 nm.
const CURVE: (f64, f64) = (1.5139, 0.010_45);

/// The index of [`prism`] at `nm`, from the curve above.
fn index_at(nm: f64) -> f64 {
    let um = nm * 1.0e-3;
    CURVE.0 + CURVE.1 / (um * um)
}

/// A colorless, singly refracting stone with the curve [`CURVE`].
fn prism() -> GemMaterial {
    let mut material = GemMaterial::new_custom("prism", 1.544, 0.0, 0.0, [0.0; 3]);
    material.dispersion = DispersionModel::Cauchy {
        a: 1.5139,
        b: 0.010_45,
        c: 0.0,
    };
    material
}

/// The wedge whose bottom facet is tilted by `tilt` degrees: the table `y <= 1`, the bottom
/// through `x sin(tilt) - y cos(tilt) <= 1`, the walls `+x`, `-x`, `+z`, `-z` at 2.
pub(super) fn wedge(tilt: f64) -> Vec<GpuFacetPlane> {
    let (sin, cos) = tilt.to_radians().sin_cos();
    let bottom = DVec3::new(sin, -cos, 0.0).as_vec3();
    [
        (Vec3::Y, 1.0),
        (bottom, 1.0),
        (Vec3::X, 2.0),
        (Vec3::NEG_X, 2.0),
        (Vec3::Z, 2.0),
        (Vec3::NEG_Z, 2.0),
    ]
    .into_iter()
    .map(|(normal, offset)| GpuFacetPlane::new(normal, -offset))
    .collect()
}

pub(super) fn prepare<'a>(planes: &'a [GpuFacetPlane], material: &GemMaterial) -> PreparedEval<'a> {
    PreparedEval::new(StoneGeometry::planes_only(planes), material).expect("planes")
}

/// The unit direction at `degrees` from `-y` towards `+x`.
fn heading(degrees: f64) -> Vec3 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    DVec3::new(sin, -cos, 0.0).as_vec3()
}

/// The ray along `heading(degrees)` that meets `point`.
pub(super) fn aimed(point: Vec3, degrees: f64) -> Ray {
    let dir = heading(degrees);
    Ray {
        origin: point - dir * 5.0,
        dir,
    }
}

/// The first leaf of the cell of `ray` that `wanted` accepts, with its path.
pub(super) fn leaf_where(
    eval: &PreparedEval<'_>,
    ray: Ray,
    wanted: impl Fn(&Leaf, &[(u16, PathEvent)]) -> bool,
) -> (Leaf, Vec<u16>) {
    let mut buffers = CellBuffers::new(false);
    trace_cell(eval, ray, &mut buffers);
    for leaf in &buffers.leaves {
        let start = usize::from(leaf.path_start);
        let path = &buffers.facets[start..start + usize::from(leaf.path_len)];
        let events: Vec<_> = path_events(path).collect();
        if wanted(leaf, &events) {
            return (*leaf, path.to_vec());
        }
    }
    panic!("no such leaf among {:?}", buffers.leaves);
}

/// The first leaf of the cell of `ray` with the events `expected`, with its path.
fn leaf_with(eval: &PreparedEval<'_>, ray: Ray, expected: &[(u16, PathEvent)]) -> (Leaf, Vec<u16>) {
    leaf_where(eval, ray, |_, events| events == expected)
}

pub(super) fn spread(eval: &PreparedEval<'_>, ray: Ray, leaf: &Leaf, path: &[u16]) -> Option<f32> {
    leaf_dispersion(eval.stone(), eval, ray, leaf, path)
}

/// The directions in which the path leaves at 420 nm and at 620 nm.
pub(super) fn exits(
    eval: &PreparedEval<'_>,
    ray: Ray,
    leaf: &Leaf,
    path: &[u16],
) -> [Option<Vec3>; 2] {
    let replay = Replay::new(eval.stone(), eval, ray, leaf.ray, path).expect("the ray meets it");
    let branches = replay
        .guest_branches(eval.figure_optics(), leaf)
        .expect("the leaf is found again");
    eval.fire_optics()
        .map(|optics| replay.host_exit(optics, branches))
}

/// Asserts that `dir` is within a thousandth of a degree of `expected`.
pub(super) fn same_direction(dir: Option<Vec3>, expected: Vec3, what: &str) {
    let dir = dir.unwrap_or_else(|| panic!("{what}: no direction"));
    let apart = separation_deg(dir, expected);
    assert!(apart < 1.0e-3, "{what}: {dir} against {expected}, {apart}");
}

/// Asserts that `spread` is within a thousandth of a degree of `expected` degrees.
pub(super) fn degrees(spread: Option<f32>, expected: f64) {
    let spread = f64::from(spread.expect("paired"));
    assert!(
        (spread - expected).abs() < 1.0e-3,
        "{spread} against {expected}"
    );
}

/// Fails when the pair is read at other wavelengths (the F and C lines among them),
/// the crystal of one wavelength is built from the other's indices, or the indices at the F and C lines move.
///
/// `n = 1.5 + 0.01 / lambda^2` gives 1.5 + 0.01/0.1764 = 1.556689 at 420 nm, 1.526015 at
/// 620 nm, 1.542320 at 486.1 nm and 1.523216 at 656.3 nm.
#[test]
fn the_evaluation_holds_both_wavelengths_of_the_pair() {
    let planes = wedge(30.0);
    let mut material = prism();
    material.dispersion = DispersionModel::Cauchy {
        a: 1.5,
        b: 0.01,
        c: 0.0,
    };
    let close = |value: f32, expected: f64| {
        assert!(
            (f64::from(value) - expected).abs() < 1.0e-6,
            "{value} against {expected}"
        );
    };
    let eval = prepare(&planes, &material);
    let [blue, red] = eval.fire_optics();
    close(blue.index, 1.556_689_3);
    close(red.index, 1.526_014_6);
    // The F and C lines of the same curve.
    close(material.dispersion.evaluate(486.1), 1.542_320_3);
    close(material.dispersion.evaluate(656.3), 1.523_216_4);
    assert!(blue.crystal.is_none() && red.crystal.is_none());

    // Birefringent: the extraordinary curve is `1.6 + 0.02 / lambda^2`.
    let mut material = GemMaterial::by_name("Quartz").expect("a built-in material");
    material.dispersion = DispersionModel::Cauchy {
        a: 1.5,
        b: 0.01,
        c: 0.0,
    };
    material.uniaxial_extraordinary_dispersion = Some(DispersionModel::Cauchy {
        a: 1.6,
        b: 0.02,
        c: 0.0,
    });
    let eval = prepare(&planes, &material);
    for (optics, ordinary, extraordinary) in [
        (eval.fire_optics()[0], 1.556_689_3, 1.713_378_7),
        (eval.fire_optics()[1], 1.526_014_6, 1.652_029_1),
    ] {
        let crystal = optics.crystal.expect("birefringent");
        close(crystal.indices.y, ordinary);
        close(crystal.indices.z, extraordinary);
    }
}

/// Fails when the spread of one refraction is not the difference of the two Snell angles, or
/// the re-trace reads an index of another wavelength.
///
/// Light falls through the table at normal incidence and meets the bottom of the 30 degree
/// wedge at 30 degrees from its normal. It leaves at `asin(n sin 30)` from that normal, on
/// the side of `-x`, that is at `30 - asin(n / 2)` from `-y`.
#[test]
fn a_prism_spreads_by_the_textbook_angle() {
    let planes = wedge(30.0);
    let eval = prepare(&planes, &prism());
    let ray = aimed(Vec3::new(0.0, 1.0, 0.125), 0.0);
    let (leaf, path) = leaf_with(&eval, ray, &[(TABLE, Passes), (BOTTOM, Passes)]);
    let out = [420.0, 620.0].map(|nm| (index_at(nm) * 0.5).asin().to_degrees());
    for (dir, angle) in exits(&eval, ray, &leaf, &path).into_iter().zip(out) {
        same_direction(dir, heading(30.0 - angle), "exit");
    }
    assert!(out[0] - out[1] > 1.0, "{out:?}");
    degrees(spread(&eval, ray, &leaf, &path), out[0] - out[1]);
}

/// Fails when parallel faces give a spread, or light that leaves alike is not exactly 0.
#[test]
fn a_plate_has_no_dispersion() {
    let planes = plate(1.5).planes;
    let eval = prepare(&planes, &prism());
    let crossing = [(0, Passes), (1, Passes)];
    let ray = aimed(Vec3::new(-1.0, 0.5, 0.125), 40.0);
    let (leaf, path) = leaf_with(&eval, ray, &crossing);
    let tilted = spread(&eval, ray, &leaf, &path).expect("paired");
    assert!(tilted < 1.0e-3, "{tilted}");

    let ray = aimed(Vec3::new(-1.0, 0.5, 0.125), 0.0);
    let (leaf, path) = leaf_with(&eval, ray, &crossing);
    let normal = spread(&eval, ray, &leaf, &path).map(f32::to_bits);
    assert_eq!(normal, Some(0.0_f32.to_bits()));

    // A stone whose index does not depend on the wavelength, through a wedge.
    let planes = wedge(30.0);
    let flat = GemMaterial::new_custom("flat", 1.544, 0.0, 0.0, [0.0; 3]);
    let eval = prepare(&planes, &flat);
    let ray = aimed(Vec3::new(-0.2, 1.0, 0.125), 30.0);
    let (leaf, path) = leaf_with(&eval, ray, &[(TABLE, Passes), (BOTTOM, Passes)]);
    let flat = spread(&eval, ray, &leaf, &path).map(f32::to_bits);
    assert_eq!(flat, Some(0.0_f32.to_bits()));
}

/// Fails when the first entry is replayed as a reflection (it would never meet the second
/// facet) or at one index for both wavelengths.
///
/// At 30 degrees on the table the light runs inside at `a = asin(0.5 / n)` from `-y`. It
/// meets the bottom at `30 - a` from its normal and leaves at `b = asin(n sin(30 - a))`
/// from it, that is at `30 - b` from `-y`.
#[test]
fn the_first_entry_is_the_refraction_into_the_stone() {
    let planes = wedge(30.0);
    let eval = prepare(&planes, &prism());
    let ray = aimed(Vec3::new(-0.2, 1.0, 0.125), 30.0);
    let (leaf, path) = leaf_with(&eval, ray, &[(TABLE, Passes), (BOTTOM, Passes)]);
    let out = [420.0, 620.0].map(|nm| {
        let n = index_at(nm);
        let inside = (0.5 / n).asin();
        (n * (30.0_f64.to_radians() - inside).sin())
            .asin()
            .to_degrees()
    });
    for (dir, angle) in exits(&eval, ray, &leaf, &path).into_iter().zip(out) {
        same_direction(dir, heading(30.0 - angle), "exit");
    }
    assert!(out[0] - out[1] > 0.5, "{out:?}");
    degrees(spread(&eval, ray, &leaf, &path), out[0] - out[1]);
}

/// Fails when a re-trace that meets another surface than the path names is followed on.
///
/// Light enters the plate at 60 degrees and runs at `a = asin(sin 60 / n)`: 33.4 degrees at
/// 420 nm, 34.1 at 589.3 nm, 34.2 at 620 nm. It enters where the 589.3 nm light goes just
/// past the lower edge of the wall `+x` and the 420 nm light just short of it.
#[test]
fn a_path_that_changes_facet_is_unpaired() {
    let planes = plate(1.5).planes;
    let eval = prepare(&planes, &prism());
    let reach = |nm: f64| (60.0_f64.to_radians().sin() / index_at(nm)).asin().tan();
    let entry = f64_to_f32(4.0 - f64::midpoint(reach(420.0), reach(589.3)));
    assert!(reach(589.3) - reach(420.0) > 0.01);
    let ray = aimed(Vec3::new(entry, 0.5, 0.125), 60.0);
    let (leaf, path) = leaf_with(&eval, ray, &[(0, Passes), (2, Reflects), (1, Passes)]);
    let [blue, red] = exits(&eval, ray, &leaf, &path);
    assert!(blue.is_none(), "420 nm meets the bottom first: {blue:?}");
    assert!(red.is_some(), "620 nm meets the wall as 589.3 nm does");
    assert_eq!(spread(&eval, ray, &leaf, &path), None);
}

/// Fails when a passage out of the stone that does not exist at one wavelength is paired.
///
/// The bottom is tilted 0.2 degrees less than the critical angle at 589.3 nm, so light that
/// falls in at normal incidence leaves there at 589.3 nm and at 620 nm and is totally
/// reflected at 420 nm.
#[test]
fn an_exit_that_becomes_total_is_unpaired() {
    let critical = |nm: f64| index_at(nm).recip().asin().to_degrees();
    let tilt = critical(589.3) - 0.2;
    assert!(critical(420.0) < tilt && tilt < critical(620.0), "{tilt}");
    let planes = wedge(tilt);
    let eval = prepare(&planes, &prism());
    let ray = aimed(Vec3::new(0.0, 1.0, 0.125), 0.0);
    let (leaf, path) = leaf_with(&eval, ray, &[(TABLE, Passes), (BOTTOM, Passes)]);
    let [blue, red] = exits(&eval, ray, &leaf, &path);
    assert!(blue.is_none() && red.is_some(), "{blue:?} {red:?}");
    assert_eq!(spread(&eval, ray, &leaf, &path), None);
}

/// Fails when a reflection is judged by what the surface transmits at the other wavelength.
///
/// The bottom reflects totally at 420 nm and in part at 620 nm. The reflected light runs
/// at `2 tilt` from the vertical, hits the wall `-x`, which it meets at `s = -cos(2 tilt)`
/// as the sine of incidence, and leaves at `asin(n s)` above `-x`.
#[test]
fn a_reflection_inside_the_path_does_not_unpair() {
    let tilt = index_at(589.3).recip().asin().to_degrees() - 0.2;
    let planes = wedge(tilt);
    let eval = prepare(&planes, &prism());
    let ray = aimed(Vec3::new(0.0, 1.0, 0.125), 0.0);
    let path_of = [(TABLE, Passes), (BOTTOM, Reflects), (WALL_LEFT, Passes)];
    let (leaf, path) = leaf_with(&eval, ray, &path_of);
    let sine = (2.0 * tilt).to_radians().cos();
    assert!(sine > 0.1, "{sine}");
    let out = [420.0, 620.0].map(|nm| (index_at(nm) * sine).asin());
    for (dir, angle) in exits(&eval, ray, &leaf, &path).into_iter().zip(out) {
        let expected = DVec3::new(-angle.cos(), angle.sin(), 0.0).as_vec3();
        same_direction(dir, expected, "exit");
    }
    degrees(
        spread(&eval, ray, &leaf, &path),
        (out[0] - out[1]).to_degrees(),
    );
}

/// Fails when a path with a wrong surface, a surface that is never met or a cell ray that
/// misses the stone is given a spread.
#[test]
fn a_path_that_cannot_be_followed_is_unpaired() {
    let planes = wedge(30.0);
    let eval = prepare(&planes, &prism());
    let ray = aimed(Vec3::new(0.0, 1.0, 0.125), 0.0);
    let (leaf, path) = leaf_with(&eval, ray, &[(TABLE, Passes), (BOTTOM, Passes)]);
    assert!(spread(&eval, ray, &leaf, &path).is_some());

    let mut wrong = path.clone();
    wrong[1] = WALL_LEFT;
    assert_eq!(spread(&eval, ray, &leaf, &wrong), None);
    // After the light has left a convex stone there is nothing to meet.
    let mut longer = path.clone();
    longer.push(TABLE);
    longer[1] |= crate::color::metrics::FACET_PASSES;
    assert_eq!(spread(&eval, ray, &leaf, &longer), None);
    assert_eq!(spread(&eval, ray, &leaf, &[]), None);
    let past = aimed(Vec3::new(9.0, 1.0, 0.125), 0.0);
    assert_eq!(spread(&eval, past, &leaf, &path), None);
}

/// Fails when a rough facet is drawn with another seed or event number at one wavelength, at
/// one index for both, or is not drawn at all.
///
/// The reference is the production sampler at the indices of the curve written here: at a
/// rough facet the direction is that of the micro-normal the sampler draws.
#[test]
fn a_frosted_surface_is_drawn_again_at_each_wavelength() {
    let planes = wedge(30.0);
    let finishes: Vec<_> = (0..6)
        .map(|at| {
            if at == usize::from(BOTTOM) {
                FacetFinish::Frosted
            } else {
                FacetFinish::Polished
            }
        })
        .collect();
    let prism = prism();
    let eval = PreparedEval::new_finished(
        FinishedStone::new(StoneGeometry::planes_only(&planes), &finishes),
        &prism,
    )
    .expect("planes");
    let outward = Vec3::from_array(planes[usize::from(BOTTOM)].normal);
    let mut checked = 0;
    for step in 0_u8..200 {
        let offset = 0.005 * f32::from(step);
        let x = offset - 0.5;
        let ray = aimed(Vec3::new(x, 1.0, 0.125), 0.0);
        let hit = eval.stone().intersect(ray).expect("the table");
        let seed = path_seed(ray.origin + hit.t * ray.dir, ray.dir);
        let cos_i = Vec3::NEG_Y.dot(outward).clamp(0.0, 1.0);
        let drawn = [589.3, 420.0, 620.0].map(|nm| {
            let index = f64_to_f32(index_at(nm));
            frosted_from_inside(index, outward, Vec3::NEG_Y, cos_i, seed, 1)
        });
        if !drawn.iter().all(|event| event.crossed) {
            continue;
        }
        let (leaf, path) = leaf_with(&eval, ray, &[(TABLE, Passes), (BOTTOM, Passes)]);
        same_direction(Some(leaf.dir), drawn[0].dir, "the chain");
        let [blue, red] = exits(&eval, ray, &leaf, &path);
        same_direction(blue, drawn[1].dir, "420 nm");
        same_direction(red, drawn[2].dir, "620 nm");
        let expected = separation_deg(drawn[1].dir, drawn[2].dir);
        assert!(expected > 1.0e-2, "{expected}");
        degrees(spread(&eval, ray, &leaf, &path), expected);
        checked += 1;
        if checked == 3 {
            break;
        }
    }
    assert_eq!(checked, 3);
}
