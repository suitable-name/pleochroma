//! One hit in a crystal: fixtures, the energy of a hit, the guest, missing answers.
//!
//! The reference for every vector is `BoundaryChannel::stokes` of a solver call the test makes
//! itself; the reference for every power is that the shares add up to the light that arrived.

use glam::Vec3;

use super::{super::interface::to_plane_of_incidence, *};
use crate::optics::{
    birefringence::BiaxialIndicatrix,
    raytracer::refraction::boundary::{BoundaryIncident, solve_crystal_boundary},
};

mod axis;
mod cell;
mod side;

/// A uniaxial crystal with the indices of quartz; the critical angle of its ordinary wave is
/// `asin(1 / 1.544)`, 40.4 degrees.
fn quartz(axis: Vec3) -> BoundaryCrystal {
    BoundaryCrystal::uniaxial(1.544, 1.553, axis)
}

/// An optic axis oblique to every plane the tests meet.
fn oblique_axis() -> Vec3 {
    Vec3::new(0.5, 0.6, 0.62).normalize()
}

fn biaxial_indicatrix() -> BiaxialIndicatrix {
    BiaxialIndicatrix::from_gamma_axis(1.60, 1.65, 1.75, Vec3::new(1.0, 0.1, 0.2).normalize())
}

fn biaxial() -> BoundaryCrystal {
    BoundaryCrystal::biaxial(biaxial_indicatrix())
}

/// A wave direction inside the stone, oblique to the coordinate axes.
fn inner_k() -> Vec3 {
    Vec3::new(0.3, -0.9, 0.2).normalize()
}

const fn hit(normal: Vec3) -> HitRecord {
    HitRecord {
        t: 1.0,
        normal,
        facet_idx: 0,
    }
}

/// A facet that light along `k` meets from inside at `tilt_deg` to its normal.
fn facet(k: Vec3, tilt_deg: f32, azimuth_deg: f32) -> HitRecord {
    let first = k.any_orthonormal_vector();
    let second = k.cross(first);
    let (sin_az, cos_az) = azimuth_deg.to_radians().sin_cos();
    let side = first * cos_az + second * sin_az;
    let (sin_tilt, cos_tilt) = tilt_deg.to_radians().sin_cos();
    hit((k * cos_tilt + side * sin_tilt).normalize())
}

/// The normal of the plane of incidence of light along `k` at the outward normal `normal`.
fn plane_of(k: Vec3, normal: Vec3) -> Vec3 {
    to_plane_of_incidence(StokesVector::unpolarized(1.0), k, normal, None).1
}

/// A direct solver call at a surface with the outward normal `normal`.
fn direct(
    crystal: BoundaryCrystal,
    k: Vec3,
    normal: Vec3,
    inside: bool,
    second_mode: bool,
    carried_e: Option<Vec3>,
) -> BoundaryChannels {
    let incident = BoundaryIncident {
        direction: k,
        normal: if inside { -normal } else { normal },
        s_axis: plane_of(k, normal),
        inside,
        second_mode,
        carried_e,
    };
    solve_crystal_boundary(incident, crystal).expect("the solver answers")
}

const fn coherent_ray(number: u8, k: Vec3, stokes: StokesVector) -> CrystalRay {
    CrystalRay::Coherent {
        number,
        k,
        s: k,
        plane_normal: Vec3::ZERO,
        stokes,
        record: None,
    }
}

/// A single-mode ray without a plane of its vectors, so that no rotation precedes its hit.
const fn single(number: u8, second: bool, k: Vec3, [host, guest]: [StokesVector; 2]) -> CrystalRay {
    CrystalRay::Mode {
        number,
        second,
        k,
        s: k,
        plane_normal: Vec3::ZERO,
        carried_e: None,
        n: 1.544,
        host,
        guest,
        host_record: None,
        guest_record: None,
    }
}

const fn light(intensity: f32) -> StokesVector {
    StokesVector::unpolarized(intensity)
}

/// The leaves, the continuing rays and the unresolved share of a step together.
fn total_power(step: &CrystalStep) -> f32 {
    let leaves: f32 = step.leaves.iter().flatten().map(CrystalLeaf::weight).sum();
    let rays: f32 = step
        .rays
        .iter()
        .flatten()
        .map(|next| next.ray.power())
        .sum();
    leaves + rays + step.unresolved
}

fn rays_of(step: &CrystalStep) -> Vec<NextRay> {
    step.rays.into_iter().flatten().collect()
}

fn leaves_of(step: &CrystalStep) -> Vec<CrystalLeaf> {
    step.leaves.into_iter().flatten().collect()
}

/// The bits of a vector, a negative zero counted as zero.
fn bits(stokes: StokesVector) -> [u32; 4] {
    [stokes.i, stokes.q, stokes.u, stokes.v].map(|component| (component + 0.0).to_bits())
}

fn assert_close(got: StokesVector, expected: StokesVector) {
    let pairs = [
        (got.i, expected.i),
        (got.q, expected.q),
        (got.u, expected.u),
        (got.v, expected.v),
    ];
    assert!(
        pairs.iter().all(|(a, b)| (a - b).abs() < 1e-6),
        "{got:?} vs {expected:?}"
    );
}

/// The intensity each crystal slot of an answer gives the light `incident`.
fn slot_intensities(answer: &BoundaryChannels, incident: StokesVector) -> [f32; 2] {
    [1, 2].map(|slot| {
        answer.channels[slot].map_or(0.0, |channel| channel.stokes(incident).intensity())
    })
}

/// Fails if a hit loses or makes energy: a leaf, ray or unresolved share is dropped, counted
/// twice, or a missing solve is read as no light.
#[test]
fn one_hit_conserves_the_power_of_a_ray() {
    let k = inner_k();
    let partly = StokesVector::new(1.0, 0.3, -0.2, 0.1);
    let (mut with_air, mut without_air) = (0, 0);
    for crystal in [quartz(oblique_axis()), biaxial()] {
        for tilt in [
            2.0, 8.0, 14.0, 20.0, 25.0, 30.0, 34.0, 36.0, 38.0, 42.0, 44.0, 50.0, 58.0, 66.0, 75.0,
        ] {
            for azimuth in [20.0, 200.0] {
                let surface = facet(k, tilt, azimuth);
                let rays = [
                    (single(0, false, k, [light(0.7), light(0.3)]), false),
                    (single(1, true, k, [light(0.7), light(0.3)]), false),
                    (coherent_ray(0, k, partly), true),
                ];
                for (ray, split) in rays {
                    let step = step_crystal_ray(&ray, split, &surface, crystal);
                    assert_eq!(step.unresolved, 0.0, "tilt {tilt}: {ray:?}");
                    assert!(
                        (total_power(&step) - 1.0).abs() < 1e-6,
                        "tilt {tilt} azimuth {azimuth}: {} from {ray:?}",
                        total_power(&step)
                    );
                    if step.leaves[0].is_some() {
                        with_air += 1;
                    } else {
                        without_air += 1;
                    }
                }
            }
        }
    }
    assert!(with_air > 0 && without_air > 0, "{with_air} {without_air}");
}

/// Fails if the guest's cross channel is not fed back into the host's mode.
#[test]
fn guest_light_can_return_to_its_host() {
    let crystal = quartz(oblique_axis());
    let k = inner_k();
    let surface = facet(k, 55.0, 20.0);
    let ray = single(0, false, k, [light(0.0), light(1.0)]);
    let guest = direct(crystal, k, surface.normal, true, true, None);
    let expected = guest.channels[1]
        .expect("the guest has a channel into the host's mode")
        .stokes(light(1.0));
    assert!(expected.intensity() > 1e-4, "{expected:?}");
    let step = step_crystal_ray(&ray, false, &surface, crystal);
    let [next] = rays_of(&step)[..] else {
        panic!("one ray: {step:?}");
    };
    let CrystalRay::Mode { second, host, .. } = next.ray else {
        panic!("a single-mode ray: {next:?}");
    };
    assert!(!second);
    assert_eq!(bits(host), bits(expected));
}

/// A side with only its second mode open, for a single-mode and for a coherent ray.
fn assert_only_the_second_mode_open() {
    // Only the second mode open: along Y across the axis X the second wave has the index 1.8
    // and its field on X. At 70 degrees the tangential index 1.8 sin 70 = 1.69 is above the
    // ordinary index 1.5 and above 1, so neither the first mode nor the air wave exists.
    let positive = BoundaryCrystal::uniaxial(1.5, 1.8, Vec3::X);
    let (sin, cos) = 70.0_f32.to_radians().sin_cos();
    let surface = hit(Vec3::new(0.0, cos, sin).normalize());
    let answer = direct(positive, Vec3::Y, surface.normal, true, true, None);
    let open = answer.channels.each_ref().map(Option::is_some);
    assert_eq!(open, [false, false, true]);
    let ray = single(0, true, Vec3::Y, [light(1.0), light(0.0)]);
    let step = step_crystal_ray(&ray, false, &surface, positive);
    assert!((total_power(&step) - 1.0).abs() < 1e-6, "{step:?}");
    assert_eq!(step.unresolved, 0.0);
    // The same answer for a coherent ray that may split: one ray, of the second mode.
    let answers = HitAnswers {
        plane_normal: plane_of(Vec3::Y, surface.normal),
        host_in: light(1.0),
        guest_in: light(0.0),
        host: Some(answer),
        guest: None,
    };
    let step = combine_hit(&coherent_ray(0, Vec3::Y, light(1.0)), true, &answers);
    let [next] = rays_of(&step)[..] else {
        panic!("one ray: {step:?}");
    };
    assert!(matches!(
        next.ray,
        CrystalRay::Mode {
            number: 0,
            second: true,
            ..
        }
    ));
    assert!(!next.split_available);
    assert!((total_power(&step) - 1.0).abs() < 1e-6, "{step:?}");
}

/// Fails if a closed own channel does not exchange host and guest with their records, or if a
/// side with only its second mode open loses the light or keeps the first mode.
#[test]
fn a_closed_channel_changes_the_roles() {
    assert_only_the_second_mode_open();
    // The host's own channel taken out of a real answer.
    let crystal = quartz(oblique_axis());
    let k = inner_k();
    let surface = facet(k, 55.0, 20.0);
    let mut host = direct(crystal, k, surface.normal, true, false, None);
    let guest = direct(crystal, k, surface.normal, true, true, None);
    let turns_host = host.channels[2].expect("open").stokes(light(0.7));
    let stays_guest = guest.channels[2].expect("open").stokes(light(0.3));
    let turns_guest = guest.channels[1].expect("open").stokes(light(0.3));
    host.channels[1] = None;
    let mut first = LeafPaths::NONE;
    first.principal = [1.0, 0.0, 0.0];
    let mut other = LeafPaths::NONE;
    other.principal = [0.0, 1.0, 0.0];
    let mut ray = single(1, false, k, [light(0.7), light(0.3)]);
    if let CrystalRay::Mode {
        host_record,
        guest_record,
        ..
    } = &mut ray
    {
        (*host_record, *guest_record) = (Some(first), Some(other));
    }
    let answers = HitAnswers {
        plane_normal: plane_of(k, surface.normal),
        host_in: light(0.7),
        guest_in: light(0.3),
        host: Some(host),
        guest: Some(guest),
    };
    let step = combine_hit(&ray, false, &answers);
    let [next] = rays_of(&step)[..] else {
        panic!("one ray: {step:?}");
    };
    let CrystalRay::Mode {
        number,
        second,
        n,
        host: new_host,
        guest: new_guest,
        host_record,
        guest_record,
        ..
    } = next.ray
    else {
        panic!("a single-mode ray: {next:?}");
    };
    assert_eq!((number, second), (1, true));
    let (_, _, index) = host.channels[2].expect("open").field.expect("single mode");
    assert_eq!(n.to_bits(), index.to_bits());
    let sum = StokesVector::new(
        turns_host.i + stays_guest.i,
        turns_host.q + stays_guest.q,
        turns_host.u + stays_guest.u,
        turns_host.v + stays_guest.v,
    );
    assert_close(new_host, sum);
    assert_close(new_guest, turns_guest);
    let weight = turns_host.i + stays_guest.i;
    let mixed = host_record.expect("kept").principal;
    assert!((mixed[0] - turns_host.i / weight).abs() < 1e-6, "{mixed:?}");
    assert!(
        (mixed[1] - stays_guest.i / weight).abs() < 1e-6,
        "{mixed:?}"
    );
    assert_eq!(guest_record, Some(other));
}

/// Fails if a hit whose host or coherent solve has no answer keeps any light or emits a leaf.
#[test]
fn a_host_without_an_answer_ends_the_ray() {
    let crystal = quartz(oblique_axis());
    let k = inner_k();
    let surface = facet(k, 25.0, 20.0);
    let guest = direct(crystal, k, surface.normal, true, true, None);
    let answers = HitAnswers {
        plane_normal: plane_of(k, surface.normal),
        host_in: light(0.7),
        guest_in: light(0.3),
        host: None,
        guest: Some(guest),
    };
    let ray = single(0, false, k, [light(0.7), light(0.3)]);
    let step = combine_hit(&ray, false, &answers);
    assert_eq!(step.leaves, [None, None]);
    assert_eq!(step.rays, [None, None]);
    assert_eq!(step.unresolved, 0.7_f32 + 0.3_f32);
    let step = combine_hit(&coherent_ray(0, k, light(0.7)), true, &answers);
    assert_eq!(step.rays, [None, None]);
    assert_eq!(step.unresolved, 0.7);
}

/// Fails if a missing guest answer also ends the host, or if the guest's light is dropped.
#[test]
fn a_guest_without_an_answer_loses_only_the_guest() {
    let crystal = quartz(oblique_axis());
    let k = inner_k();
    let surface = facet(k, 25.0, 20.0);
    let host = direct(crystal, k, surface.normal, true, false, None);
    let answers = HitAnswers {
        plane_normal: plane_of(k, surface.normal),
        host_in: light(0.7),
        guest_in: light(0.3),
        host: Some(host),
        guest: None,
    };
    let ray = single(0, false, k, [light(0.7), light(0.3)]);
    let step = combine_hit(&ray, false, &answers);
    assert_eq!(step.unresolved, 0.3);
    assert_eq!(rays_of(&step).len(), 1);
    let leaves = leaves_of(&step);
    assert!(leaves.len() == 1 && !leaves[0].guest, "{leaves:?}");
    assert!((total_power(&step) - 1.0).abs() < 1e-6, "{step:?}");
}

/// Fails if the guest is solved with the host's field: at an exact degeneracy the solver takes
/// the carried field, so the guest would take the host's wave again.
///
/// The fixture is exact by construction. The principal indices 1.25, 1.75 and 8.75 have
/// `1 / n^2` in the ratio 49 : 25 : 1. A wave `(sin t, 0, cos t)` in the principal frame has
/// one mode along the second axis with `1 / n^2 = 25` and one in the plane of the first and
/// third with `49 cos^2 t + sin^2 t` (in the same unit), so the two meet where
/// `49 - 48 sin^2 t = 25`, at `t = 45` degrees: along `(1, 0, 1)`. The facet normal Z makes the
/// solver's frame a signed permutation, so the direction reaches the eigenfields unchanged, and
/// the two shifted coefficients cancel to the rounding of an `f64` (below `6e-16`), far below
/// the limit `128 eps * 0.313 = 9e-15`.
#[test]
fn the_guest_is_solved_without_a_carried_field() {
    let crystal = BoundaryCrystal::biaxial(BiaxialIndicatrix::new(
        1.25,
        1.75,
        8.75,
        glam::Mat3::IDENTITY,
    ));
    let k = Vec3::new(1.0, 0.0, 1.0).normalize();
    let surface = hit(Vec3::Z);
    // Both are fields of this wave: D along Y gives E along Y, D along (1, 0, -1) gives
    // E = D / n^2 along (49, 0, -1).
    let along_y = direct(crystal, k, surface.normal, true, false, Some(Vec3::Y));
    let in_plane = Vec3::new(49.0, 0.0, -1.0).normalize();
    let along_plane = direct(crystal, k, surface.normal, true, false, Some(in_plane));
    let first = slot_intensities(&along_y, light(1.0));
    let second = slot_intensities(&along_plane, light(1.0));
    assert!(
        (first[0] - second[0]).abs() > 0.5,
        "the degeneracy is not reached: {first:?} {second:?}"
    );

    // Half of each: the reflected light is shared by both channels.
    let mixed = Vec3::new(49.0, 25.0 * std::f32::consts::SQRT_2, -1.0).normalize();
    let mut ray = single(0, false, k, [light(0.6), light(0.4)]);
    if let CrystalRay::Mode { carried_e, n, .. } = &mut ray {
        (*carried_e, *n) = (Some(mixed), 1.75);
    }
    let answers = solve_hit(&ray, &surface, crystal);
    let host = answers.host.expect("the host is answered");
    let guest = answers.guest.expect("the guest is answered");
    let reference = direct(crystal, k, surface.normal, true, true, None);
    assert_eq!(
        format!("{:?}", guest.channels),
        format!("{:?}", reference.channels)
    );
    let of_host = slot_intensities(&host, light(1.0));
    let of_guest = slot_intensities(&guest, light(1.0));
    assert!(
        (of_host[0] - of_guest[0]).abs() > 0.2,
        "{of_host:?} {of_guest:?}"
    );
}

/// Fails if a source file of the step reads the solver's answer to unpolarized light, which is
/// the wrong power for every vector that is handed in; also if a file is split out and not
/// listed here.
#[test]
fn no_power_is_read_from_an_unpolarized_answer() {
    let needle = concat!("unpolarized", "_power");
    let root = include_str!("../crystal.rs");
    let root = root.split("#[cfg(test)]").next().expect("a first part");
    let files = [
        ("channels", include_str!("channels.rs")),
        ("combine", include_str!("combine.rs")),
        ("entry", include_str!("entry.rs")),
        ("material", include_str!("material.rs")),
        ("records", include_str!("records.rs")),
        ("scatter", include_str!("scatter.rs")),
        ("solve", include_str!("solve.rs")),
    ];
    let declared: Vec<&str> = root
        .lines()
        .filter_map(|line| line.strip_prefix("mod ")?.strip_suffix(';'))
        .collect();
    assert_eq!(declared, files.map(|(name, _)| name));
    assert!(!root.contains(needle), "crystal.rs");
    for (name, source) in files {
        assert!(!source.contains(needle), "{name}.rs");
    }
}
