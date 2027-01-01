//! Coherent rays, the optic axis, splitting once, and re-entries.

use glam::Vec3;

use super::*;

/// The coherent ray that enters the quartz with its axis on Y at normal incidence.
fn axial_entry() -> (CrystalStep, BoundaryChannels) {
    let surface = hit(Vec3::Y);
    let step = enter_crystal(Vec3::NEG_Y, light(1.0), &surface, quartz(Vec3::Y), None);
    let reference = direct(
        quartz(Vec3::Y),
        Vec3::NEG_Y,
        surface.normal,
        false,
        false,
        None,
    );
    (step, reference)
}

/// A surface that light along -Y meets from inside at 40 degrees.
fn tilted_facet() -> HitRecord {
    let (sin, cos) = 40.0_f32.to_radians().sin_cos();
    hit(Vec3::new(sin, -cos, 0.0).normalize())
}

/// The answers of a single-mode host whose reflected side is the coherent channel of a solve
/// along the axis, with a guest of the channels of a solve at 30 degrees.
fn coherent_host_answers(host_in: f32, guest_in: f32) -> HitAnswers {
    let along = direct(quartz(Vec3::Y), Vec3::Y, Vec3::Y, true, false, None);
    let crystal_channel = along.channels[1].expect("a crystal channel");
    assert!(crystal_channel.field.is_none(), "{crystal_channel:?}");
    assert!(along.channels[2].is_none());
    let k = Vec3::new(0.3, 0.9, 0.2).normalize();
    let surface = facet(k, 30.0, 0.0);
    let guest = direct(quartz(Vec3::Y), k, surface.normal, true, true, None);
    HitAnswers {
        plane_normal: plane_of(Vec3::Y, Vec3::Y),
        host_in: light(host_in),
        guest_in: light(guest_in),
        host: Some(along),
        guest: Some(guest),
    }
}

/// Fails if the entry along the optic axis starts two rays or loses the coherent vector.
#[test]
fn a_ray_along_the_optic_axis_is_one_coherent_ray() {
    let (step, reference) = axial_entry();
    let [next] = rays_of(&step)[..] else {
        panic!("one ray: {step:?}");
    };
    let CrystalRay::Coherent { number, stokes, .. } = next.ray else {
        panic!("a coherent ray: {next:?}");
    };
    assert_eq!(number, 0);
    assert!(next.split_available);
    let channel = reference.channels[1].expect("coherent channel");
    assert!(channel.field.is_none());
    assert_eq!(bits(stokes), bits(channel.stokes(light(1.0))));
    assert!((total_power(&step) - 1.0).abs() < 1e-6, "{step:?}");
}

/// Fails if the first separating facet does not split the coherent ray into the rays 0 and 1.
#[test]
fn a_coherent_ray_splits_at_the_first_separating_facet() {
    let (entry, _) = axial_entry();
    let ray = rays_of(&entry)[0];
    let CrystalRay::Coherent {
        stokes,
        k,
        plane_normal,
        ..
    } = ray.ray
    else {
        panic!("a coherent ray: {ray:?}");
    };
    let surface = tilted_facet();
    let turned = to_plane_of_incidence(stokes, k, surface.normal, Some(plane_normal)).0;
    let reference = direct(quartz(Vec3::Y), k, surface.normal, true, false, None);
    let step = step_crystal_ray(&ray.ray, ray.split_available, &surface, quartz(Vec3::Y));
    let rays = rays_of(&step);
    assert_eq!(rays.len(), 2, "{step:?}");
    for ((next, slot), expected_number) in rays.iter().zip([1, 2]).zip([0, 1]) {
        assert!(!next.split_available);
        let CrystalRay::Mode {
            number,
            second,
            host,
            guest,
            ..
        } = next.ray
        else {
            panic!("a single-mode ray: {next:?}");
        };
        assert_eq!((number, second), (expected_number, expected_number == 1));
        let channel = reference.channels[slot].expect("open");
        assert_eq!(bits(host), bits(channel.stokes(turned)));
        assert_eq!(guest.intensity(), 0.0);
    }
    assert!((total_power(&step) - stokes.intensity()).abs() < 1e-6);
}

/// Fails if a wave on the axis to within the solver's limit is taken as one mode, or a wave
/// farther away as both polarizations.
///
/// The solver's limit is 8 eps of an `f32`, 9.5e-7 rad: 2e-7 rad is inside it, 1e-3 rad is
/// not. Vectors along and across `s` (`q` = 1 and -1) have different transmittances.
#[test]
fn a_wave_on_the_axis_is_solved_with_its_whole_vector() {
    let (sin, cos) = 25.0_f32.to_radians().sin_cos();
    let surface = hit(Vec3::new(sin, -cos, 0.0).normalize());
    let weights = |beside: f32| {
        let k = Vec3::new(beside, -1.0, 0.0).normalize();
        [1.0, -1.0].map(|q| {
            let vector = StokesVector::new(1.0, q, 0.0, 0.0);
            let ray = single(0, false, k, [vector, light(0.0)]);
            let step = step_crystal_ray(&ray, false, &surface, quartz(Vec3::Y));
            step.leaves[0].expect("below the critical angle").weight()
        })
    };
    let [along, across] = weights(2e-7);
    assert!((along - across).abs() > 1e-3, "{along} {across}");
    let [along, across] = weights(1e-3);
    assert_eq!(along.to_bits(), across.to_bits());
}

/// Fails if a coherent ray of a biaxial crystal is solved as anything but the first mode with
/// its intensity.
#[test]
fn a_coherent_ray_in_a_biaxial_crystal_is_solved_as_the_first_mode() {
    let k = inner_k();
    let surface = facet(k, 30.0, 20.0);
    let step_of = |vector| step_crystal_ray(&coherent_ray(0, k, vector), true, &surface, biaxial());
    let plain = step_of(light(1.0));
    let polarized = step_of(StokesVector::new(1.0, 0.6, 0.48, 0.2));
    assert_eq!(plain, polarized);
    let answers = HitAnswers {
        plane_normal: plane_of(k, surface.normal),
        host_in: light(1.0),
        guest_in: light(0.0),
        host: Some(direct(biaxial(), k, surface.normal, true, false, None)),
        guest: None,
    };
    assert_eq!(
        plain,
        combine_hit(&coherent_ray(0, k, light(1.0)), true, &answers)
    );
}

/// Fails if a ray that becomes coherent again gets a new number or may split again.
#[test]
fn a_ray_that_became_coherent_again_keeps_its_number() {
    let answers = coherent_host_answers(0.7, 0.0);
    let ray = single(1, false, Vec3::Y, [light(0.7), light(0.0)]);
    let step = combine_hit(&ray, true, &answers);
    let [next] = rays_of(&step)[..] else {
        panic!("one ray: {step:?}");
    };
    let CrystalRay::Coherent {
        number,
        k,
        stokes,
        plane_normal,
        ..
    } = next.ray
    else {
        panic!("a coherent ray: {next:?}");
    };
    assert_eq!((number, next.split_available), (1, false));
    let surface = tilted_facet();
    let turned = to_plane_of_incidence(stokes, k, surface.normal, Some(plane_normal)).0;
    let reference = direct(quartz(Vec3::Y), k, surface.normal, true, false, None);
    let [first, second] = slot_intensities(&reference, turned);
    let step = step_crystal_ray(&next.ray, next.split_available, &surface, quartz(Vec3::Y));
    let [after] = rays_of(&step)[..] else {
        panic!("one ray: {step:?}");
    };
    let CrystalRay::Mode {
        number,
        second: host_is_second,
        host,
        guest,
        ..
    } = after.ray
    else {
        panic!("a single-mode ray: {after:?}");
    };
    assert_eq!(number, 1);
    assert_eq!(host_is_second, second > first);
    assert_eq!(host.intensity().to_bits(), first.max(second).to_bits());
    assert_eq!(guest.intensity().to_bits(), first.min(second).to_bits());
}

/// Fails if the light the guest reflects is left out of a ray that becomes coherent.
#[test]
fn a_coherent_host_takes_the_guests_reflected_light() {
    let answers = coherent_host_answers(0.6, 0.4);
    let ray = single(0, false, Vec3::Y, [light(0.6), light(0.4)]);
    let step = combine_hit(&ray, false, &answers);
    let [next] = rays_of(&step)[..] else {
        panic!("one ray: {step:?}");
    };
    let CrystalRay::Coherent { stokes, .. } = next.ray else {
        panic!("a coherent ray: {next:?}");
    };
    let host = answers.host.expect("host").channels[1]
        .expect("coherent")
        .stokes(light(0.6));
    let guest = answers.guest.expect("guest");
    let first = guest.channels[1].expect("open").stokes(light(0.4));
    let second = guest.channels[2].expect("open").stokes(light(0.4));
    assert!(first.i + second.i > 1e-3, "{first:?} {second:?}");
    assert_close(
        stokes,
        StokesVector::new(
            host.i + first.i + second.i,
            host.q + first.q + second.q,
            host.u + first.u + second.u,
            host.v + first.v + second.v,
        ),
    );
    assert!((total_power(&step) - 1.0).abs() < 1e-6, "{step:?}");
}

/// Fails if the split state is derived from the ray number: the same two-channel answer splits
/// only the coherent ray that has not split yet.
#[test]
fn mode_zero_remembers_prior_split() {
    let crystal = quartz(oblique_axis());
    let k = inner_k();
    let surface = facet(k, 55.0, 20.0);
    let answer = direct(crystal, k, surface.normal, true, false, None);
    let [first, second] = [1, 2].map(|slot| answer.channels[slot].expect("two channels"));
    let (first, second) = (first.stokes(light(1.0)), second.stokes(light(1.0)));
    let answers = HitAnswers {
        plane_normal: plane_of(k, surface.normal),
        host_in: light(1.0),
        guest_in: light(0.0),
        host: Some(answer),
        guest: None,
    };
    let mut record = LeafPaths::NONE;
    record.principal = [0.25, 0.5, 0.75];
    let mut initial = coherent_ray(0, k, light(1.0));
    initial.start_record(Some(record));

    let split = combine_hit(&initial, true, &answers);
    let both = rays_of(&split);
    assert_eq!(both.len(), 2, "{split:?}");
    for (next, (number, expected)) in both.iter().zip([(0, first), (1, second)]) {
        let CrystalRay::Mode {
            number: got,
            host,
            host_record,
            ..
        } = next.ray
        else {
            panic!("a single-mode ray: {next:?}");
        };
        assert_eq!((got, next.split_available), (number, false));
        assert_eq!(bits(host), bits(expected));
        assert_eq!(host_record, Some(record));
    }

    // Ray 0 after the split, a rejoined coherent ray 0, and ray 1 in both forms.
    let mut rejoined = coherent_ray(0, k, light(1.0));
    rejoined.start_record(Some(record));
    let mut one = coherent_ray(1, k, light(1.0));
    one.start_record(Some(record));
    let mut one_mode = single(1, false, k, [light(1.0), light(0.0)]);
    one_mode.start_record(Some(record));
    let later = [
        (both[0].ray, both[0].split_available, 0),
        (both[0].ray, true, 0),
        (rejoined, false, 0),
        (one, false, 1),
        (one_mode, false, 1),
    ];
    for (ray, available, number) in later {
        let step = combine_hit(&ray, available, &answers);
        assert_one_ray_of(&step, &ray, number, [first, second], record);
    }
}

/// `step` continues `ray` as one ray of `number` with the two reflected vectors `modes` of the
/// shared answer: a single-mode ray keeps its mode, a coherent one takes the stronger.
fn assert_one_ray_of(
    step: &CrystalStep,
    ray: &CrystalRay,
    number: u8,
    [first, second]: [StokesVector; 2],
    record: LeafPaths,
) {
    let [next] = rays_of(step)[..] else {
        panic!("no second split: {step:?}");
    };
    assert_eq!(next.ray.number(), number, "{ray:?}");
    assert!(!next.split_available);
    assert_eq!(step.unresolved, 0.0);
    assert!((total_power(step) - 1.0).abs() < 1e-6, "{step:?}");
    let CrystalRay::Mode {
        second: host_is_second,
        host,
        guest,
        host_record,
        ..
    } = next.ray
    else {
        panic!("a single-mode ray: {next:?}");
    };
    assert_eq!(host_record, Some(record));
    let takes_second = matches!(ray, CrystalRay::Coherent { .. }) && second.i > first.i;
    assert_eq!(host_is_second, takes_second);
    let (host_is, guest_is) = if takes_second {
        (second, first)
    } else {
        (first, second)
    };
    assert_close(host, host_is);
    assert_close(guest, guest_is);
}

/// The entry of a cell starts the rays 0 and 1 with the vectors `modes` of the two channels.
fn assert_two_entry_rays(entry: &CrystalStep, [first, second]: [StokesVector; 2]) {
    let rays = rays_of(entry);
    assert_eq!(rays.len(), 2, "{entry:?}");
    for (next, (number, expected)) in rays.iter().zip([(0, first), (1, second)]) {
        let CrystalRay::Mode {
            number: got, host, ..
        } = next.ray
        else {
            panic!("a single-mode ray: {next:?}");
        };
        assert_eq!((got, next.split_available), (number, false));
        assert_eq!(bits(host), bits(expected));
    }
    assert!((total_power(entry) - 1.0).abs() < 1e-6, "{entry:?}");
}

/// Fails if a re-entry starts two rays, renumbers the branch, may split again, or does not
/// take the stronger channel as its host.
#[test]
fn a_reentry_continues_as_one_ray_of_its_number() {
    let crystal = quartz(oblique_axis());
    let k = inner_k();
    let surface = hit(Vec3::Y);
    let vector = StokesVector::new(1.0, 0.4, 0.2, 0.1);
    let branch = Some(Rejoin {
        number: 1,
        record: None,
    });
    let reference = direct(crystal, k, surface.normal, false, false, None);
    let [first, second] = [1, 2].map(|slot| {
        reference.channels[slot]
            .expect("two channels")
            .stokes(vector)
    });

    let entry = enter_crystal(k, vector, &surface, crystal, None);
    assert_two_entry_rays(&entry, [first, second]);

    let again = enter_crystal(k, vector, &surface, crystal, branch);
    let [next] = rays_of(&again)[..] else {
        panic!("one ray: {again:?}");
    };
    let CrystalRay::Mode {
        number,
        host,
        guest,
        ..
    } = next.ray
    else {
        panic!("a single-mode ray: {next:?}");
    };
    assert_eq!((number, next.split_available), (1, false));
    let (strong, weak) = if second.i > first.i {
        (second, first)
    } else {
        (first, second)
    };
    assert_eq!(bits(host), bits(strong));
    assert_eq!(bits(guest), bits(weak));
    assert_eq!(leaves_of(&again)[0].ray, 1);
    assert!((total_power(&again) - 1.0).abs() < 1e-6, "{again:?}");

    let axial = enter_crystal(Vec3::NEG_Y, vector, &surface, quartz(Vec3::Y), branch);
    let [next] = rays_of(&axial)[..] else {
        panic!("one ray: {axial:?}");
    };
    assert!(matches!(next.ray, CrystalRay::Coherent { number: 1, .. }));
    assert!(!next.split_available);
    assert!((total_power(&axial) - 1.0).abs() < 1e-6, "{axial:?}");
}
