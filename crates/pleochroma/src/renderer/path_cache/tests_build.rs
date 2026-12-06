//! Tests of the branch tree: energy, the first-surface Fresnel term, dispersion and determinism.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3};

use super::{
    bounce::principal_weights,
    build::{
        DISPERSION_GATE_BG, LOWER_SLOT, PruneBy, TraceKit, UPPER_SLOT, crosses_oct_seam,
        principal_alphas, trended_weights,
    },
    record::{
        COMB_NM, DERIVATIVE_SPAN_NM, DispersionShift, ExitRecord, FLAG_GLARE, REFERENCE_NM,
        REFERENCE_SLOT, oct_decode, oct_encode,
    },
    signature::fold_sig,
    tests_support::{Rig, angle_between, dispersive_glass, glass, uniaxial_glass},
};
use crate::{
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::GemMaterial,
        raytracer::{
            Ray, absorption::channel_absorption_alphas_assigned,
            intersect_stone::intersect_stone_soa_side, transport::PreparedMaterial,
        },
    },
    renderer::whitted::{CUTOFF, fresnel::fresnel_unpolarised_f32},
};

const SIZE: u32 = 16;

/// The ray through the centre of pixel `(x, y)` of the 16 x 16 test frame.
fn pixel_ray(rig: &Rig, x: u32, y: u32) -> Ray {
    rig.camera
        .generate_ray(x as f32, y as f32, SIZE as f32, SIZE as f32, 0.0, 0.0)
}

fn with_kit<R>(
    rig: &Rig,
    max_bounces: u32,
    gate: f32,
    f: impl FnOnce(&TraceKit<'_, '_>) -> R,
) -> R {
    let prepared = PreparedMaterial::new(&rig.material);
    let kit = TraceKit::new(
        &rig.planes,
        &rig.soa,
        &prepared,
        (max_bounces, CUTOFF),
        gate,
    );
    f(&kit)
}

/// Leaves, dropped branches and bounce-capped branches must add up to the unit of camera light.
fn accounted_energy(rig: &Rig, ray: Ray) -> f32 {
    with_kit(rig, 12, DISPERSION_GATE_BG, |kit| {
        let tree = kit.trace(ray, REFERENCE_SLOT, PruneBy::MaxChannel);
        let leaves: f32 = tree.leaves.iter().map(|leaf| leaf.weight[0]).sum();
        let pruned: f32 = tree.pruned.iter().map(|p| p.mean).sum();
        leaves + pruned + tree.truncated
    })
}

#[test]
fn white_stone_accounts_for_all_the_light_it_receives() {
    let rig = Rig::brilliant(glass());
    for (x, y) in [(8, 8), (5, 9), (10, 6), (7, 3)] {
        let total = accounted_energy(&rig, pixel_ray(&rig, x, y));
        assert!((total - 1.0).abs() < 2.0e-3, "pixel ({x}, {y}): {total}");
    }
}

#[test]
fn uniaxial_stone_accounts_for_the_light_it_receives_through_the_closed_form_solves() {
    let rig = Rig::brilliant(uniaxial_glass());
    for (x, y) in [(8, 8), (5, 9), (10, 6)] {
        let total = accounted_energy(&rig, pixel_ray(&rig, x, y));
        assert!((total - 1.0).abs() < 2.0e-2, "pixel ({x}, {y}): {total}");
    }
}

#[test]
fn the_first_surface_reflection_is_the_unpolarized_fresnel_reflectance() {
    let rig = Rig::brilliant(glass());
    let ray = pixel_ray(&rig, 8, 8);
    let (hit, _) = intersect_stone_soa_side(ray, &rig.soa, rig.planes.len(), &[])
        .expect("the centre ray hits the stone");
    let cos_i = (-ray.dir.dot(hit.normal)).clamp(0.0, 1.0);
    let index = rig.material.dispersion.evaluate(560.0);
    let expected = fresnel_unpolarised_f32(cos_i, 1.0 / index);
    with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| {
        let tree = kit.trace(ray, REFERENCE_SLOT, PruneBy::MaxChannel);
        let glare: Vec<_> = tree
            .leaves
            .iter()
            .filter(|leaf| leaf.flags & FLAG_GLARE != 0)
            .collect();
        assert_eq!(glare.len(), 1, "exactly one first-surface reflection");
        for weight in glare[0].weight {
            assert!(
                (weight - expected).abs() < 2.0e-3,
                "reflectance {weight} vs Fresnel {expected}"
            );
        }
    });
}

#[test]
fn a_non_dispersive_stone_has_no_derivative_and_no_per_bin_records() {
    let rig = Rig::brilliant(glass());
    with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| {
        assert!(!kit.all_per_bin());
        let mut records = 0;
        for y in (4..12).step_by(2) {
            for x in (4..12).step_by(2) {
                let output = kit.position(pixel_ray(&rig, x, y));
                for record in &output.records {
                    records += 1;
                    assert!(!record.is_per_bin(), "pixel ({x}, {y})");
                    assert_eq!(record.ddir_dlambda, [0, 0]);
                }
            }
        }
        assert!(records > 0);
    });
}

#[test]
fn the_dispersion_derivative_reproduces_the_per_bin_directions_on_sapphire() {
    let sapphire = GemMaterial::by_name("Sapphire").expect("Sapphire is a built-in material");
    let rig = Rig::brilliant(sapphire);
    let shift = DispersionShift::new(&rig.material);
    with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| {
        assert!(!kit.all_per_bin(), "sapphire is below the dispersion gate");
        let mut compared = 0;
        let mut worst = 0.0_f32;
        let mut curvature = 0.0_f32;
        for (x, y) in [(8, 8), (6, 9), (10, 7), (9, 5)] {
            let ray = pixel_ray(&rig, x, y);
            let output = kit.position(ray);
            let reference = kit.trace(ray, REFERENCE_SLOT, PruneBy::MaxChannel);
            let lower = kit.trace(ray, LOWER_SLOT, PruneBy::Hero(LOWER_SLOT));
            let upper = kit.trace(ray, UPPER_SLOT, PruneBy::Hero(UPPER_SLOT));
            for record in output.records.iter().filter(|r| !r.is_per_bin()) {
                let at = |tree: &super::build::Tree| {
                    tree.leaves
                        .iter()
                        .find(|leaf| fold_sig(leaf.branch) == record.signature)
                        .map(|leaf| leaf.dir)
                };
                if let (Some(low), Some(high), Some(middle)) =
                    (at(&lower), at(&upper), at(&reference))
                {
                    compared += 1;
                    // What a straight line through the end points cannot follow: the distance of
                    // the 560 nm direction from the chord midpoint (half the second difference).
                    curvature = curvature.max(angle_between((low + high).normalize(), middle));
                    worst = worst
                        .max(angle_between(record.direction_at(510.0, &shift), low))
                        .max(angle_between(record.direction_at(610.0, &shift), high));
                }
            }
        }
        assert!(compared > 0, "no merged record had a per-wavelength twin");
        // With the index shift the 510 and 610 nm directions are reproduced up to the second
        // order of the index step (`curvature`, a few tenths of a milliradian on sapphire), which
        // is below the bound derived for a straight line in the wavelength. Beyond that only the
        // 16-bit octahedral and half-float quantization may remain, well below 1e-4 rad.
        assert!(
            worst < curvature + 1.0e-4,
            "worst direction error {worst} rad over {compared} records, curvature {curvature}"
        );
    });
}

#[test]
fn the_direction_follows_the_per_wavelength_trees_away_from_the_neighbours_on_sapphire() {
    let sapphire = GemMaterial::by_name("Sapphire").expect("Sapphire is a built-in material");
    let rig = Rig::brilliant(sapphire);
    let shift = DispersionShift::new(&rig.material);
    with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| {
        for slot in [0_usize, 1] {
            let lambda = COMB_NM[slot];
            let (mut matched, mut sum_index, mut sum_line) = (0_u32, 0.0_f32, 0.0_f32);
            let (mut worst_index, mut worst_line) = (0.0_f32, 0.0_f32);
            for (x, y) in [(8, 8), (6, 9), (10, 7), (9, 5)] {
                let ray = pixel_ray(&rig, x, y);
                let output = kit.position(ray);
                let tree = kit.trace(ray, slot, PruneBy::Hero(slot));
                for record in output.records.iter().filter(|r| !r.is_per_bin()) {
                    let Some(leaf) = tree
                        .leaves
                        .iter()
                        .find(|leaf| fold_sig(leaf.branch) == record.signature)
                    else {
                        continue;
                    };
                    matched += 1;
                    let by_index = angle_between(record.direction_at(lambda, &shift), leaf.dir);
                    let by_line = angle_between(
                        record.direction_at_shift((lambda - REFERENCE_NM) / DERIVATIVE_SPAN_NM),
                        leaf.dir,
                    );
                    sum_index += by_index;
                    sum_line += by_line;
                    worst_index = worst_index.max(by_index);
                    worst_line = worst_line.max(by_line);
                }
            }
            assert!(matched > 0, "{lambda} nm: no merged record had a tree twin");
            let mean_index = sum_index / matched as f32;
            let mean_line = sum_line / matched as f32;
            println!(
                "{lambda} nm, {matched} records: index shift worst {worst_index} mean \
                 {mean_index} rad, straight line worst {worst_line} mean {mean_line} rad"
            );
            assert!(
                mean_index < 0.5 * mean_line,
                "{lambda} nm: mean angle {mean_index} rad by the index shift against {mean_line} \
                 rad by the straight line"
            );
        }
    });
}

#[test]
fn the_wavelength_trend_of_the_weights_follows_the_neighbour_ratios_on_sapphire() {
    let sapphire = GemMaterial::by_name("Sapphire").expect("Sapphire is a built-in material");
    let shift = DispersionShift::new(&sapphire);
    let shifts: [f32; COMB_NM.len()] = COMB_NM.map(|lambda| shift.at(lambda));
    let reference = [1.0_f32; COMB_NM.len()];
    let trended = trended_weights(&reference, (0.9936, 1.0050), &shifts);
    assert_eq!(
        trended[REFERENCE_SLOT], 1.0,
        "the reference slot is unchanged"
    );
    assert!(
        (trended[0] - 0.9728).abs() < 3.0e-3,
        "410 nm: {} against 0.9728",
        trended[0]
    );
    assert!(
        (trended[7] - 1.0144).abs() < 3.0e-3,
        "760 nm: {} against 1.0144",
        trended[7]
    );
    let mut no_lower = reference;
    no_lower[LOWER_SLOT] = 0.0;
    assert_eq!(
        trended_weights(&no_lower, (0.9936, 1.0050), &shifts),
        no_lower
    );
}

#[test]
fn the_stored_weights_follow_the_per_wavelength_trees_away_from_the_neighbours_on_sapphire() {
    let sapphire = GemMaterial::by_name("Sapphire").expect("Sapphire is a built-in material");
    let rig = Rig::brilliant(sapphire);
    with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| {
        for slot in [0_usize, 1, 6, 7] {
            let lambda = COMB_NM[slot];
            let (mut matched, mut sum_stored, mut sum_reference) = (0_u32, 0.0_f32, 0.0_f32);
            for (x, y) in [(8, 8), (6, 9), (10, 7), (9, 5)] {
                let ray = pixel_ray(&rig, x, y);
                let output = kit.position(ray);
                let reference = kit.trace(ray, REFERENCE_SLOT, PruneBy::MaxChannel);
                let tree = kit.trace(ray, slot, PruneBy::Hero(slot));
                for record in output.records.iter().filter(|r| !r.is_per_bin()) {
                    let own = tree
                        .leaves
                        .iter()
                        .find(|leaf| fold_sig(leaf.branch) == record.signature);
                    let reference_leaf = reference
                        .leaves
                        .iter()
                        .find(|leaf| fold_sig(leaf.branch) == record.signature);
                    let (Some(own), Some(reference_leaf)) = (own, reference_leaf) else {
                        continue;
                    };
                    let own_weight = own.smooth[slot];
                    if own_weight < 1.0e-4 {
                        continue;
                    }
                    matched += 1;
                    sum_stored += (record.weights()[slot] / own_weight - 1.0).abs();
                    sum_reference += (reference_leaf.smooth[slot] / own_weight - 1.0).abs();
                }
            }
            assert!(matched > 0, "{lambda} nm: no merged record had a tree twin");
            let mean_stored = sum_stored / matched as f32;
            let mean_reference = sum_reference / matched as f32;
            println!(
                "{lambda} nm, {matched} records: mean |ratio - 1| stored {mean_stored}, \
                 reference tree {mean_reference}"
            );
            if mean_reference > 2.0e-3 {
                assert!(
                    mean_stored < 0.5 * mean_reference,
                    "{lambda} nm: stored weights are off by {mean_stored} against \
                     {mean_reference} for the reference tree's weights"
                );
            }
        }
    });
}

#[test]
fn the_material_gate_makes_every_record_per_bin() {
    let rig = Rig::brilliant(dispersive_glass());
    with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| {
        assert!(kit.all_per_bin());
        let output = kit.position(pixel_ray(&rig, 8, 8));
        assert_ne!(output.records, [] as [ExitRecord; 0]);
        let mut bins = Vec::new();
        for record in &output.records {
            assert!(record.is_per_bin());
            let weights = record.weights();
            assert!(weights[record.bin()] > 0.0);
            for (slot, weight) in weights.iter().enumerate() {
                if slot != record.bin() {
                    assert_eq!(*weight, 0.0);
                }
            }
            bins.push(record.bin());
        }
        bins.sort_unstable();
        bins.dedup();
        assert!(bins.len() >= 2, "bins seen: {bins:?}");
    });
}

#[test]
fn a_divergent_facet_sequence_produces_per_bin_records() {
    let rig = Rig::brilliant(dispersive_glass());
    // The gate is lifted so only the facet-sequence test can ask for per-bin records.
    with_kit(&rig, 12, 10.0, |kit| {
        assert!(!kit.all_per_bin());
        let (mut per_bin, mut merged) = (0, 0);
        for y in 4..12 {
            for x in 4..12 {
                for record in kit.position(pixel_ray(&rig, x, y)).records {
                    if record.is_per_bin() {
                        per_bin += 1;
                    } else {
                        merged += 1;
                    }
                }
            }
        }
        assert!(
            per_bin > 0,
            "a stone this dispersive must split some branch"
        );
        assert!(merged > 0, "most branches are still merged");
    });
}

#[test]
fn a_position_is_deterministic() {
    for material in [glass(), uniaxial_glass(), dispersive_glass()] {
        let rig = Rig::brilliant(material);
        let ray = pixel_ray(&rig, 7, 8);
        let first = with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| kit.position(ray));
        let second = with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| kit.position(ray));
        assert_eq!(first.records, second.records);
        assert_eq!(first.residual.to_bits(), second.residual.to_bits());
        assert_eq!(first.signature, second.signature);
    }
}

#[test]
fn a_ray_that_misses_the_stone_is_one_direct_record() {
    let rig = Rig::brilliant(glass());
    let ray = Ray {
        origin: Vec3::new(0.0, 5.0, 0.0),
        dir: Vec3::new(1.0, 0.2, 0.0).normalize(),
    };
    with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| {
        let output = kit.position(ray);
        assert_eq!(output.records.len(), 1);
        assert!(output.records[0].is_direct());
        assert_eq!(output.residual, 0.0);
        assert_eq!(output.signature, 0);
        assert!(angle_between(output.records[0].direction(), ray.dir) < 1.0e-4);
        for weight in output.records[0].weights() {
            assert_eq!(weight, 1.0);
        }
    });
}

/// Per-bin trees prune by the heaviest channel, so a branch that survives in any wavelength bin has
/// its record in every bin, absorbed there or not: the cover test then finds the branch whatever
/// bin the hero of a completion sample falls in. The stone is colored but not dispersive; the
/// gate below zero only turns the per-bin records on.
#[test]
fn a_colored_stone_records_every_surviving_branch_in_all_eight_bins() {
    let mut material =
        GemMaterial::new_custom("cache test colored glass", 1.62, 0.0, 0.0, [0.3, 0.6, 0.9]);
    material.absorption_path_scale *= 4.0;
    let rig = Rig::brilliant(material);
    with_kit(&rig, 12, -1.0, |kit| {
        assert!(kit.all_per_bin());
        let mut checked = 0;
        for y in (4..12).step_by(2) {
            for x in (4..12).step_by(2) {
                let output = kit.position(pixel_ray(&rig, x, y));
                let mut bins: BTreeMap<u32, u8> = BTreeMap::new();
                for record in &output.records {
                    assert!(record.is_per_bin());
                    *bins.entry(record.signature).or_insert(0) |= 1 << record.bin();
                }
                for (signature, mask) in bins {
                    assert_eq!(
                        mask, 0xff,
                        "pixel ({x}, {y}): branch {signature:#x} lacks a bin"
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 0);
    });
}

/// A stone that absorbs the 410 nm channel far beyond 88 nepers while the other channels stay
/// clear: the record of that channel keeps the absorption-free weight, and the absorbed weight at
/// its own wavelength is exactly zero (`exp` of a huge negative number). A tree that carried the
/// absorbed intensity and divided `exp(-tau)` out afterwards would store zero there, or overflow.
#[test]
fn a_channel_absorbed_beyond_88_nepers_still_has_its_record() {
    let mut material = glass();
    material.absorption =
        AbsorptionTensor::isotropic(vec![AbsorptionBand::new(COMB_NM[0], 10.0, 1.0e9)]);
    let alphas = principal_alphas(&material, &COMB_NM);
    assert!(alphas[0][0] > 1.0e6, "the premise: {:?}", alphas[0]);
    assert!(alphas[7][0] < 1.0e-3, "the premise: {:?}", alphas[7]);
    let rig = Rig::brilliant(material);
    with_kit(&rig, 12, -1.0, |kit| {
        assert!(kit.all_per_bin());
        let mut dark = 0;
        for y in (4..12).step_by(2) {
            for x in (4..12).step_by(2) {
                for record in kit.position(pixel_ray(&rig, x, y)).records {
                    if record.bin() != 0 || !record.has_depth() {
                        continue;
                    }
                    dark += 1;
                    assert!(record.weights()[0] > 0.0, "pixel ({x}, {y})");
                    assert_eq!(kit.comb_weights(&record)[0], 0.0, "pixel ({x}, {y})");
                }
            }
        }
        assert!(dark > 0, "no record in the absorbed bin");
    });
}

/// Two exit directions on either side of the fold of the octahedral map are not neighbours of
/// the map, however close they are on the sphere.
#[test]
fn directions_across_the_octahedral_fold_are_not_merged() {
    let above = Vec3::new(0.002, 0.99, -0.1).normalize();
    let across = Vec3::new(-0.002, 0.99, -0.1).normalize();
    // Nearly the same direction, but the encoding jumps between them.
    let jump = oct_encode(above) - oct_encode(across);
    assert!(
        jump.abs().max_element() > 0.05,
        "the premise: a jump of {jump}"
    );
    assert!(crosses_oct_seam(above, across));
    // The same pair above the equator is continuous.
    let upper = Vec3::new(0.002, 0.99, 0.1).normalize();
    let upper_across = Vec3::new(-0.002, 0.99, 0.1).normalize();
    assert!(!crosses_oct_seam(upper, upper_across));
    // Directions on one side of the fold are fine.
    assert!(!crosses_oct_seam(
        above,
        Vec3::new(0.2, 0.9, -0.1).normalize()
    ));
}

/// The decode of a position that left the square continues the map across the edge, and decodes
/// a negative zero to the same direction as a positive one; no position decodes to a direction with the wrong sign.
#[test]
fn the_octahedral_decode_is_total_and_continuous_across_the_edge() {
    // Inside the square nothing changes: encode then decode returns the direction.
    for dir in [
        Vec3::new(0.3, 0.8, -0.5),
        Vec3::new(-0.6, 0.1, 0.75),
        Vec3::new(0.05, -0.99, -0.1),
    ] {
        let dir = dir.normalize();
        assert!(angle_between(oct_decode(oct_encode(dir)), dir) < 1.0e-5);
    }
    // A position just past the edge is the mirrored position just inside it.
    let outside = oct_decode(Vec2::new(1.05, 0.3));
    let inside = oct_decode(Vec2::new(0.95, -0.3));
    assert!(angle_between(outside, inside) < 1.0e-5);
    let outside = oct_decode(Vec2::new(-0.2, -1.1));
    let inside = oct_decode(Vec2::new(0.2, -0.9));
    assert!(angle_between(outside, inside) < 1.0e-5);
    // Negative zero equals zero as a value.
    let (negative, positive) = (
        oct_decode(Vec2::new(-0.0, 0.9)),
        oct_decode(Vec2::new(0.0, 0.9)),
    );
    assert_eq!(negative, positive);
    // Far outside the square the result is still a unit direction.
    for p in [Vec2::new(7.0, -3.0), Vec2::new(-1.5, 40.0)] {
        assert!((oct_decode(p).length() - 1.0).abs() < 1.0e-5);
    }
}

/// `principal_weights` times the band sums is the tracer's per-channel absorption coefficient, at
/// wavelengths off the comb, for an isotropic, a uniaxial and a biaxial material with three
/// spectra.
#[test]
fn the_principal_weights_reproduce_the_tracers_absorption_coefficients() {
    let lambdas = [397.0, 431.0, 487.0, 533.0, 585.0, 612.0, 701.0, 779.0];
    let materials = [
        GemMaterial::new_custom("isotropic probe", 1.62, 0.01, 0.0, [0.3, 0.6, 0.9]),
        GemMaterial::sapphire(),
        GemMaterial::by_name("Tanzanite").expect("Tanzanite is a built-in material"),
    ];
    let directions = [
        Vec3::new(0.3, -0.9, 0.2).normalize(),
        Vec3::new(-0.6, 0.1, 0.75).normalize(),
        Vec3::new(0.05, 0.99, -0.1).normalize(),
    ];
    assert!(
        materials[2].absorption.beta_ray.is_some(),
        "the biaxial case has three spectra"
    );
    for material in &materials {
        let prepared = PreparedMaterial::new(material);
        let spectra = principal_alphas(material, &lambdas);
        for hero in [0, 4] {
            let (ctx, cache) = prepared.ray_context(lambdas, hero);
            for k_hat in directions {
                for is_ext in [false, true] {
                    let alphas = channel_absorption_alphas_assigned(&ctx, &cache, k_hat, is_ext);
                    let weights = principal_weights(&ctx, &cache, k_hat, is_ext);
                    for (k, &alpha) in alphas.iter().enumerate() {
                        let rebuilt = weights[0].mul_add(
                            spectra[k][0],
                            weights[1].mul_add(spectra[k][1], weights[2] * spectra[k][2]),
                        );
                        assert!(
                            (rebuilt - alpha).abs() <= 2.0e-5 * alpha.abs().max(1.0),
                            "{} hero {hero} ext {is_ext} channel {k}: {rebuilt} vs {alpha}",
                            material.name
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn dominant_signature_skips_a_leaf_with_a_nan_weight() {
    use super::{
        build::{Leaf, Tree},
        record::{COMB_LEN, DEPTH_LEN},
    };

    let leaf = |sig: u64, weight: [f32; COMB_LEN]| Leaf {
        node: 0,
        sig,
        branch: [0, 0],
        dir: Vec3::Z,
        weight,
        smooth: weight,
        depth: [0.0; DEPTH_LEN],
        flags: 0,
    };
    let mut tree = Tree::default();
    assert_eq!(tree.dominant_signature(), 0);
    // `total_cmp` ranks a positive NaN above every number: it must not win.
    tree.leaves = vec![
        leaf(11, [0.2; COMB_LEN]),
        leaf(22, [f32::NAN; COMB_LEN]),
        leaf(33, [0.5; COMB_LEN]),
    ];
    assert_eq!(tree.dominant_signature(), 33);

    tree.leaves = vec![leaf(22, [f32::NAN; COMB_LEN])];
    assert_eq!(tree.dominant_signature(), 0);
    assert_eq!(tree.non_finite_dropped, 0);
}
