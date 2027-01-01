//! Side records, frosted facets and the crystal of a material.

use glam::Vec3;

use super::*;
use crate::{
    color::{metrics::frosted::FrostedEvent, principal_axes::PrincipalFrame},
    optics::{materials::GemMaterial, raytracer::transport::PreparedMaterial},
};

/// A record with the path `principal` and `zone` in the second color zone.
const fn record(principal: [f32; 3], zone: [f32; 3]) -> LeafPaths {
    let mut paths = LeafPaths::NONE;
    paths.principal = principal;
    paths.zones[1] = zone;
    paths
}

fn assert_record(got: Option<LeafPaths>, expected: LeafPaths) {
    let got = got.expect("a record is kept");
    let flat = |paths: LeafPaths| {
        let mut values = paths.principal.to_vec();
        values.extend(paths.zones.iter().flatten());
        values
    };
    assert!(
        flat(got)
            .iter()
            .zip(flat(expected))
            .all(|(a, b)| (a - b).abs() < 1e-6),
        "{got:?} vs {expected:?}"
    );
}

/// Fails if `weights_of_mode` returns the other mode's triple: the reference is the field the
/// solver reports for the channel of that mode, projected on the principal axes.
#[test]
fn the_host_weights_are_those_of_the_hosts_field() {
    let uniaxial = (
        quartz(oblique_axis()),
        PrincipalFrame::uniaxial(oblique_axis(), 1.544, 1.553 - 1.544),
    );
    let two_axes = (biaxial(), PrincipalFrame::biaxial(biaxial_indicatrix()));
    let surface = hit(Vec3::Y);
    let directions: [(f32, f32); 10] = [
        (20.0, 0.0),
        (25.0, 37.0),
        (30.0, 74.0),
        (35.0, 111.0),
        (40.0, 148.0),
        (45.0, 185.0),
        (50.0, 222.0),
        (55.0, 259.0),
        (60.0, 296.0),
        (65.0, 333.0),
    ];
    let mut checked = 0;
    for (crystal, frame) in [uniaxial, two_axes] {
        for (polar, around) in directions {
            let (sin_p, cos_p) = polar.to_radians().sin_cos();
            let (sin_a, cos_a) = around.to_radians().sin_cos();
            let k = Vec3::new(sin_p * cos_a, -cos_p, sin_p * sin_a).normalize();
            let answer = direct(crystal, k, surface.normal, false, false, None);
            for (slot, second) in [(1, false), (2, true)] {
                let channel = answer.channels[slot].expect("open");
                let (field, mode, _) = channel.field.expect("single mode");
                assert_eq!(mode, second);
                let local = frame.axes().transpose() * field;
                let expected = (local * local).to_array();
                let got = weights_of_mode(&frame, crystal, channel.k, crystal.indices.y, second);
                assert!(
                    got.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-5),
                    "{k:?} second {second}: {got:?} vs {expected:?}"
                );
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 40);
}

/// Fails if a record stays with its mode's slot when its light changes the mode, if the means
/// are not weighted by the powers, or if a share without power makes a record that is not a
/// number.
#[test]
fn light_that_changes_its_mode_keeps_its_history() {
    let crystal = quartz(oblique_axis());
    let k = inner_k();
    let of_host = record([1.0, 0.0, 0.0], [0.5, 0.0, 0.0]);
    let of_guest = record([0.0, 1.0, 0.0], [0.0, 0.25, 0.0]);
    let mut ray = single(0, false, k, [light(0.7), light(0.3)]);
    if let CrystalRay::Mode {
        host_record,
        guest_record,
        ..
    } = &mut ray
    {
        (*host_record, *guest_record) = (Some(of_host), Some(of_guest));
    }
    let surface = facet(k, 25.0, 20.0);
    let host = direct(crystal, k, surface.normal, true, false, None);
    let guest = direct(crystal, k, surface.normal, true, true, None);
    // The host is the first mode: its own channel is slot 1, the guest's is slot 2.
    let [stays_host, turns_host] = slot_intensities(&host, light(0.7));
    let [turns_guest, stays_guest] = slot_intensities(&guest, light(0.3));
    let powers = [stays_host, turns_host, turns_guest, stays_guest];
    assert!(powers.iter().all(|&power| power > 1e-6), "{powers:?}");
    let answers = HitAnswers {
        plane_normal: plane_of(k, surface.normal),
        host_in: light(0.7),
        guest_in: light(0.3),
        host: Some(host),
        guest: Some(guest),
    };
    let step = combine_hit(&ray, false, &answers);
    let leaves = leaves_of(&step);
    assert_eq!(leaves.len(), 2, "{step:?}");
    assert_eq!((leaves[0].guest, leaves[0].record), (false, Some(of_host)));
    assert_eq!((leaves[1].guest, leaves[1].record), (true, Some(of_guest)));
    let CrystalRay::Mode {
        host_record,
        guest_record,
        ..
    } = rays_of(&step)[0].ray
    else {
        panic!("a single-mode ray: {step:?}");
    };
    let in_host_mode = stays_host + turns_guest;
    assert_record(
        host_record,
        record(
            [stays_host / in_host_mode, turns_guest / in_host_mode, 0.0],
            [
                0.5 * stays_host / in_host_mode,
                0.25 * turns_guest / in_host_mode,
                0.0,
            ],
        ),
    );
    let changed_over = turns_host + stays_guest;
    assert_record(
        guest_record,
        record(
            [turns_host / changed_over, stays_guest / changed_over, 0.0],
            [
                0.5 * turns_host / changed_over,
                0.25 * stays_guest / changed_over,
                0.0,
            ],
        ),
    );

    // No light at all: each side keeps its own record.
    let dark = HitAnswers {
        host_in: light(0.0),
        guest_in: light(0.0),
        ..answers
    };
    assert_records(&combine_hit(&ray, false, &dark), of_host, of_guest);
}

/// The first ray of `step` holds exactly these host and guest records.
fn assert_records(step: &CrystalStep, of_host: LeafPaths, of_guest: LeafPaths) {
    let CrystalRay::Mode {
        host_record,
        guest_record,
        ..
    } = rays_of(step)[0].ray
    else {
        panic!("a single-mode ray: {step:?}");
    };
    assert_eq!((host_record, guest_record), (Some(of_host), Some(of_guest)));
}

/// Fails if a frosted hit is sampled with the crystal's index for an extraordinary ray, or
/// leaves another vector, mode, number, index or record.
#[test]
fn a_frosted_hit_takes_the_rays_own_index() {
    let crystal = quartz(oblique_axis());
    let entry = enter_crystal(inner_k(), light(1.0), &hit(Vec3::Y), crystal, None);
    let extraordinary = rays_of(&entry)[1].ray;
    let reference = direct(crystal, inner_k(), Vec3::Y, false, false, None);
    let (_, _, index) = reference.channels[2]
        .expect("open")
        .field
        .expect("single mode");
    assert_ne!(index, crystal.indices.y);
    assert_eq!(
        frosted_index(&extraordinary, crystal).to_bits(),
        index.to_bits()
    );
    assert_eq!(crystal.indices.y, 1.544);
    let coherent = coherent_ray(1, inner_k(), light(0.6));
    assert_eq!(frosted_index(&coherent, crystal), 1.544);

    // Host 0.6 and guest 0.2: the mean record is 3 to 1.
    let mut ray = single(1, true, inner_k(), [light(0.6), light(0.2)]);
    if let CrystalRay::Mode {
        host_record,
        guest_record,
        ..
    } = &mut ray
    {
        *host_record = Some(record([1.0, 0.0, 0.0], [0.0; 3]));
        *guest_record = Some(record([0.0, 1.0, 0.0], [0.0; 3]));
    }
    let mean = record([0.75, 0.25, 0.0], [0.0; 3]);
    let dir = Vec3::new(0.1, 0.9, 0.3).normalize();
    let out = frosted_step(&ray, FrostedEvent { dir, crossed: true }, 1.61);
    let [leaf] = leaves_of(&out)[..] else {
        panic!("one leaf: {out:?}");
    };
    assert_eq!(leaf.weight(), 0.6_f32 + 0.2_f32);
    assert_eq!((leaf.dir, leaf.ray, leaf.guest), (dir, 1, false));
    assert_record(leaf.record, mean);
    assert_eq!(out.rays, [None, None]);
    assert_reflected_frosted_hit(&ray, dir, mean);
}

/// A reflected answer at the frosted hit of `ray` (number 1, host 0.6, guest 0.2).
fn assert_reflected_frosted_hit(ray: &CrystalRay, dir: Vec3, mean: LeafPaths) {
    let back = FrostedEvent {
        dir,
        crossed: false,
    };
    let stays = frosted_step(ray, back, 1.61);
    let [next] = rays_of(&stays)[..] else {
        panic!("one ray: {stays:?}");
    };
    let CrystalRay::Mode {
        number,
        second,
        k,
        s,
        carried_e,
        n,
        host,
        guest,
        host_record,
        guest_record,
        ..
    } = next.ray
    else {
        panic!("a single-mode ray: {next:?}");
    };
    assert_eq!((number, second, next.split_available), (1, false, false));
    assert_eq!((k, s, carried_e, n), (dir, dir, None, 1.61));
    let half = light(f32::midpoint(0.6_f32, 0.2_f32));
    assert_eq!((host, guest), (half, half));
    assert_record(host_record, mean);
    assert_record(guest_record, mean);
    assert_eq!(stays.leaves, [None, None]);
}

/// Fails if a frosted entry starts two rays or the second mode, takes another index, or
/// forgets the branch.
#[test]
fn a_frosted_entry_starts_one_ray_in_the_first_mode() {
    let crystal = quartz(oblique_axis());
    let dir = Vec3::new(0.2, -0.9, 0.1).normalize();
    let through = FrostedEvent { dir, crossed: true };
    let step = frosted_entry(0.8, through, crystal, None);
    assert_eq!(step.leaves, [None, None]);
    let [next] = rays_of(&step)[..] else {
        panic!("one ray: {step:?}");
    };
    let CrystalRay::Mode {
        number,
        second,
        n,
        host,
        guest,
        host_record,
        ..
    } = next.ray
    else {
        panic!("a single-mode ray: {next:?}");
    };
    assert_eq!((number, second, next.split_available), (0, false, false));
    assert_eq!(n.to_bits(), crystal.indices.y.to_bits());
    assert_eq!((host, guest, host_record), (light(0.4), light(0.4), None));

    let off = FrostedEvent {
        dir,
        crossed: false,
    };
    let step = frosted_entry(0.8, off, crystal, None);
    let [leaf] = leaves_of(&step)[..] else {
        panic!("one leaf: {step:?}");
    };
    assert_eq!((leaf.weight(), leaf.ray), (0.8, 0));
    assert_eq!(step.rays, [None, None]);

    let kept = record([0.5, 0.25, 0.125], [0.0; 3]);
    let branch = Rejoin {
        number: 1,
        record: Some(kept),
    };
    let step = frosted_entry(0.8, through, crystal, Some(branch));
    let CrystalRay::Mode {
        number,
        host_record,
        guest_record,
        ..
    } = rays_of(&step)[0].ray
    else {
        panic!("a single-mode ray: {step:?}");
    };
    assert_eq!(number, 1);
    assert_eq!((host_record, guest_record), (Some(kept), Some(kept)));
}

/// Fails if `crystal_at` takes indices or an axis other than the path tracer's at that
/// wavelength, or does not follow the dispersion.
#[test]
fn the_crystal_follows_the_wavelength() {
    let lambdas = [420.0, 460.0, 500.0, 560.0, 600.0, 620.0, 660.0, 700.0];
    for name in ["Quartz", "Tanzanite"] {
        let material = GemMaterial::by_name(name).expect("built-in material");
        let prepared = PreparedMaterial::new(&material);
        let (context, cache) = prepared.ray_context(lambdas, 0);
        for channel in [0, 3, 5] {
            let expected = cache.biaxial_ch[channel].map_or_else(
                || {
                    BoundaryCrystal::uniaxial(
                        cache.n_o_ch[channel],
                        cache.n_e_ch[channel],
                        context.c_axis,
                    )
                },
                BoundaryCrystal::biaxial,
            );
            let got = crystal_at(&material, lambdas[channel]);
            assert_eq!(got.indices, expected.indices, "{name} {channel}");
            assert_eq!(got.axes, expected.axes, "{name} {channel}");
            assert_eq!(got.ordinary_extraordinary, expected.ordinary_extraordinary);
            assert_eq!(got.ordinary_extraordinary, name == "Quartz");
        }
        assert_ne!(
            crystal_at(&material, 420.0).indices,
            crystal_at(&material, 620.0).indices
        );
    }
}
