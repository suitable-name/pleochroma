//! The spectral bump basis of an HDR lookup is built by the owner of the wavelengths (a
//! path, a frame) and carried to every lookup; no lookup keeps a basis between calls.

use super::{
    super::{
        NUM_CHANNELS,
        environment::{
            EnvironmentSource, sample_environment_channel_with_basis, sample_environment_channels,
            sample_environment_channels_with_bases,
        },
        sampling::hash_u32,
    },
    NeeContext,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::polarization::StokesVector,
    renderer::env_map::{
        EnvironmentMap, SpectralBasis, basis_builds_on_this_thread, rgb_to_spectral_radiance,
    },
};
use glam::Vec3;

/// A map that lights every direction with a distinct color per channel.
fn lit_map() -> EnvironmentMap {
    let (width, height) = (12usize, 6usize);
    let pixels = (0..height)
        .flat_map(|y| {
            (0..width).map(move |x| {
                let u = x as f32 / width as f32;
                let v = y as f32 / height as f32;
                [
                    1.7f32.mul_add(u, 0.15),
                    0.9f32.mul_add(v, 0.2),
                    u.mul_add(v, 0.05) * 2.5,
                ]
            })
        })
        .collect();
    EnvironmentMap::from_rgb(width, height, pixels).expect("self-consistent by construction")
}

fn hero_lambdas() -> [f32; NUM_CHANNELS] {
    std::array::from_fn(|k| 37.0_f32.mul_add(k as f32, 411.5))
}

fn sample_dir(i: u32) -> Vec3 {
    let a = i as f32 * 0.37;
    Vec3::new(a.sin(), (a * 0.5).cos(), a.cos() + 0.1).normalize()
}

/// The one-shot function keeps no basis between calls (two calls build two bases), and a
/// path that carries `bases = lambdas.map(SpectralBasis::at)` builds none while it looks up 64
/// directions and estimates a frosted light sample; the carried results equal the one-shot
/// results bit for bit.
#[test]
fn the_spectral_basis_is_carried_by_the_path_and_no_lookup_keeps_one_between_calls() {
    // Part 1: no memo behind the one-shot function.
    let before = basis_builds_on_this_thread();
    let first = rgb_to_spectral_radiance([0.4, 0.9, 0.2], 550.0);
    let second = rgb_to_spectral_radiance([0.4, 0.9, 0.2], 550.0);
    assert_eq!(basis_builds_on_this_thread() - before, 2);
    assert_eq!(first.to_bits(), second.to_bits());

    // Part 2: the carried bases make every lookup build nothing.
    let map = lit_map();
    let environment = EnvironmentSource::hdr(&map);
    let lambdas = hero_lambdas();
    let bases = lambdas.map(SpectralBasis::at);
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = super::super::intersect::build_plane_soa(&planes);
    let nee = NeeContext {
        environment,
        plane_soa: &plane_soa,
        tools: crate::geometry::tool::PreparedTools::none(),
        enabled: true,
        edge_band: None,
        sun_key_dir: None,
        spectral_bases: bases,
    };
    let stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let before = basis_builds_on_this_thread();
    let mut carried = Vec::new();
    for i in 0..64u32 {
        carried.push(sample_environment_channels_with_bases(
            environment,
            sample_dir(i),
            &lambdas,
            &bases,
            None,
            Vec3::ZERO,
        ));
    }
    // The one-channel miss lookup reads the carried basis of its channel.
    let mut one_channel = Vec::new();
    for i in 0..64u32 {
        one_channel.push(sample_environment_channel_with_basis(
            environment,
            sample_dir(i),
            lambdas[3],
            &bases[3],
            None,
            Vec3::ZERO,
        ));
    }
    let mut deposits = 0u32;
    for seed in 0..64u32 {
        let mut radiance = [0.0f32; NUM_CHANNELS];
        super::frosted::nee_contribution_frosted_exterior(
            &super::frosted::FrostedNeePoint {
                nee,
                origin: Vec3::ZERO,
                lambdas: &lambdas,
                ext_normal: Vec3::Y,
                rng_seed: hash_u32(seed),
                bounce: 2,
            },
            &stokes,
            &mut radiance,
        );
        if radiance.iter().any(|&r| r > 0.0) {
            deposits += 1;
        }
    }
    assert_eq!(
        basis_builds_on_this_thread() - before,
        0,
        "a carried basis must not be rebuilt by any lookup"
    );
    assert!(
        deposits >= 8,
        "the fixture must deposit often enough to exercise the carried bases: {deposits}"
    );

    // Part 3: the carried results are the one-shot results (the channel lookup too).
    for (i, value) in (0..64u32).zip(&one_channel) {
        let channel =
            sample_environment_channels(environment, sample_dir(i), &lambdas, None, Vec3::ZERO)[3];
        assert_eq!(
            value.to_bits(),
            channel.to_bits(),
            "channel 3, direction {i}"
        );
    }
    for (i, with_bases) in (0..64u32).zip(&carried) {
        let one_shot =
            sample_environment_channels(environment, sample_dir(i), &lambdas, None, Vec3::ZERO);
        assert_eq!(
            with_bases.map(f32::to_bits),
            one_shot.map(f32::to_bits),
            "direction {i}"
        );
    }
}
