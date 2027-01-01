//! Tests of the branch tree: energy, the first-surface Fresnel term, dispersion and determinism.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3};

use super::{
    bounce::principal_weights,
    build::{
        DISPERSION_GATE_BG, LOWER_SLOT, NEAR_CUTOFF_FACTOR, TraceKit, UPPER_SLOT, crosses_oct_seam,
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
    geometry::GpuFacetPlane,
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::GemMaterial,
        raytracer::{
            Camera, Ray, absorption::channel_absorption_alphas_solved,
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
    )
    .expect("the rig's material is one the cache traces");
    f(&kit)
}

/// Leaves, dropped branches and bounce-capped branches must add up to the unit of camera light.
fn accounted_energy(rig: &Rig, ray: Ray) -> f32 {
    with_kit(rig, 12, DISPERSION_GATE_BG, |kit| {
        let tree = kit.trace(ray, REFERENCE_SLOT);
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
    let (hit, _) = intersect_stone_soa_side(
        ray,
        &rig.soa,
        rig.planes.len(),
        crate::geometry::tool::PreparedTools::none(),
    )
    .expect("the centre ray hits the stone");
    let cos_i = (-ray.dir.dot(hit.normal)).clamp(0.0, 1.0);
    let index = rig.material.dispersion.evaluate(560.0);
    let expected = fresnel_unpolarised_f32(cos_i, 1.0 / index);
    with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| {
        let tree = kit.trace(ray, REFERENCE_SLOT);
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
        let mut merged = 0;
        let mut worst = 0.0_f32;
        let mut curvature = 0.0_f32;
        for (x, y) in [(8, 8), (6, 9), (10, 7), (9, 5)] {
            let ray = pixel_ray(&rig, x, y);
            let output = kit.position(ray);
            let reference = kit.trace(ray, REFERENCE_SLOT);
            let lower = kit.trace(ray, LOWER_SLOT);
            let upper = kit.trace(ray, UPPER_SLOT);
            let clear = |r: &&ExitRecord| !r.is_per_bin() && clear_of_the_cutoff(&reference, r);
            for record in output.records.iter().filter(clear) {
                merged += 1;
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
        assert!(
            merged > 0,
            "the premise: sapphire has merged records clear of the cutoff"
        );
        assert_eq!(
            compared, merged,
            "every merged record clear of the cutoff has its branch in the reference and both \
             neighbour trees"
        );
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
            let mut missed = 0_u32;
            for (x, y) in [(8, 8), (6, 9), (10, 7), (9, 5)] {
                let ray = pixel_ray(&rig, x, y);
                let output = kit.position(ray);
                let reference = kit.trace(ray, REFERENCE_SLOT);
                let tree = kit.trace(ray, slot);
                let clear = |r: &&ExitRecord| !r.is_per_bin() && clear_of_the_cutoff(&reference, r);
                for record in output.records.iter().filter(clear) {
                    let Some(leaf) = tree
                        .leaves
                        .iter()
                        .find(|leaf| fold_sig(leaf.branch) == record.signature)
                    else {
                        missed += u32::from(lost_to_pruning(&reference, record, &tree));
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
            assert_eq!(missed, 0, "{lambda} nm: merged branches lost to pruning");
            assert!(matched > 0, "{lambda} nm: no merged record had a tree twin");
            let mean_index = sum_index / matched as f32;
            let mean_line = sum_line / matched as f32;
            assert!(
                mean_index < 0.5 * mean_line,
                "{lambda} nm, {matched} records: mean angle {mean_index} rad (worst \
                 {worst_index}) by the index shift against {mean_line} rad (worst {worst_line}) \
                 by the straight line"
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
            let mut missed = 0_u32;
            for (x, y) in [(8, 8), (6, 9), (10, 7), (9, 5)] {
                let ray = pixel_ray(&rig, x, y);
                let output = kit.position(ray);
                let reference = kit.trace(ray, REFERENCE_SLOT);
                let tree = kit.trace(ray, slot);
                let clear = |r: &&ExitRecord| !r.is_per_bin() && clear_of_the_cutoff(&reference, r);
                for record in output.records.iter().filter(clear) {
                    let own = tree
                        .leaves
                        .iter()
                        .find(|leaf| fold_sig(leaf.branch) == record.signature);
                    let reference_leaf = reference
                        .leaves
                        .iter()
                        .find(|leaf| fold_sig(leaf.branch) == record.signature);
                    let (Some(own), Some(reference_leaf)) = (own, reference_leaf) else {
                        missed += u32::from(lost_to_pruning(&reference, record, &tree));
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
            assert_eq!(missed, 0, "{lambda} nm: merged branches lost to pruning");
            assert!(matched > 0, "{lambda} nm: no merged record had a tree twin");
            let mean_stored = sum_stored / matched as f32;
            let mean_reference = sum_reference / matched as f32;
            if mean_reference > 2.0e-3 {
                assert!(
                    mean_stored < 0.5 * mean_reference,
                    "{lambda} nm, {matched} records: stored weights are off by {mean_stored} \
                     against {mean_reference} for the reference tree's weights"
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

/// A ray inside the stone that meets no facet (here the stone is a slab thinner than the
/// restart offset, so the refracted ray restarts past its exit face) is not lost: the tracer
/// resolves it through `interior_exit_hit` or ends it without radiance, so its energy goes to the
/// residual (the pruned list), and the tree accounts for the unit of light.
#[test]
fn an_inside_ray_that_hits_nothing_is_counted_in_the_residual() {
    let rig = Rig::new(
        vec![
            GpuFacetPlane::new(Vec3::Y, -1.0),
            // The exit face lies 5e-5 below the entry face, inside the 1e-4 restart offset.
            GpuFacetPlane::new(Vec3::NEG_Y, 1.0 - 5.0e-5),
        ],
        glass(),
        Camera::new(0.0, std::f32::consts::FRAC_PI_2, 8.0, 24.0)
            .expect("a fixed pose is a valid camera"),
    );
    let ray = Ray {
        origin: Vec3::new(0.0, 3.0, 0.0),
        dir: Vec3::NEG_Y,
    };
    with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| {
        let tree = kit.trace(ray, REFERENCE_SLOT);
        assert_eq!(tree.leaves.len(), 1, "only the first-surface reflection");
        let leaked: f32 = tree.pruned.iter().map(|p| p.mean).sum();
        assert!(
            leaked > 0.9,
            "the transmitted light is in the residual: {leaked}"
        );
    });
    let total = accounted_energy(&rig, ray);
    assert!((total - 1.0).abs() < 2.0e-3, "accounted energy {total}");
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
                // A ray that misses the stone is one direct-view record at any dispersion (no
                // tree is traced, see `a_ray_that_misses_the_stone_is_one_direct_record`), so it
                // has no branch to cover (the per-bin premise is for hits).
                if output.records.iter().any(ExitRecord::is_direct) {
                    assert_eq!(output.records.len(), 1, "pixel ({x}, {y}) misses the stone");
                    continue;
                }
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
        // The premise: pruning each tree by the absorbed weight of its own bin alone leaves
        // a surviving branch without a record in some bin of this stone, so the test above can
        // fail.
        let mut short_branches = 0;
        for y in (4..12).step_by(2) {
            for x in (4..12).step_by(2) {
                let ray = pixel_ray(&rig, x, y);
                let mut bins: BTreeMap<u64, u8> = BTreeMap::new();
                for hero in 0..8 {
                    let tree = kit.trace_pruned_by_own_bin(ray, hero);
                    for leaf in tree.leaves.iter().filter(|leaf| leaf.smooth[hero] > 0.0) {
                        *bins.entry(leaf.sig).or_insert(0) |= 1 << hero;
                    }
                }
                short_branches += bins.values().filter(|&&mask| mask != 0xff).count();
            }
        }
        assert!(
            short_branches > 0,
            "per-bin pruning by the own bin left no branch short of a bin: the stone is too clear"
        );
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

/// Two exit directions on either side of the fold of the octahedral map are not neighbours
/// of the map, however close they are on the sphere.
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
                    let alphas =
                        channel_absorption_alphas_solved(&ctx, &cache, k_hat, is_ext, None);
                    let weights = principal_weights(&ctx, &cache, k_hat, is_ext, None);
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

/// Trees are pruned by the heaviest channel, so a branch of the reference tree is in the tree of
/// every bin. Every merged sapphire record clear of the cutoff band finds its branch in the
/// reference tree and in both neighbour trees (`merge` exempts a lighter branch from the presence
/// test, see [`clear_of_the_cutoff`]). On a strongly absorbing sapphire the heaviest-channel trees
/// still hold every such branch while trees pruned by the hero's own bin lose some, so the rule is
/// what the test checks.
#[test]
fn every_merged_sapphire_record_has_its_branch_in_the_neighbour_trees() {
    let has = |tree: &super::build::Tree, record: &ExitRecord| {
        tree.leaves
            .iter()
            .any(|leaf| fold_sig(leaf.branch) == record.signature)
    };
    let pixels = [(8, 8), (6, 9), (10, 7), (9, 5)];
    let sapphire = GemMaterial::by_name("Sapphire").expect("Sapphire is a built-in material");
    let rig = Rig::brilliant(sapphire);
    with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| {
        let (mut records, mut missing) = (0_u32, 0_usize);
        for (x, y) in pixels {
            let ray = pixel_ray(&rig, x, y);
            let trees = [
                kit.trace(ray, LOWER_SLOT),
                kit.trace(ray, UPPER_SLOT),
                kit.trace(ray, REFERENCE_SLOT),
            ];
            let clear = |r: &&ExitRecord| !r.is_per_bin() && clear_of_the_cutoff(&trees[2], r);
            for record in kit.position(ray).records.iter().filter(clear) {
                records += 1;
                missing += trees.iter().filter(|tree| !has(tree, record)).count();
            }
        }
        assert!(
            records > 0,
            "the premise: sapphire has merged records clear of the cutoff"
        );
        assert_eq!(missing, 0, "a merged record lacks its branch in a tree");
    });

    let mut absorbing = GemMaterial::sapphire();
    absorbing.absorption_path_scale *= 4.0;
    let rig = Rig::brilliant(absorbing);
    with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| {
        let (mut records, mut missing_by_heaviest, mut missing_by_own_bin) =
            (0_u32, 0_usize, 0_usize);
        for (x, y) in pixels {
            let ray = pixel_ray(&rig, x, y);
            let reference = kit.trace(ray, REFERENCE_SLOT);
            let heaviest = [kit.trace(ray, LOWER_SLOT), kit.trace(ray, UPPER_SLOT)];
            let own_bin = [
                kit.trace_pruned_by_own_bin(ray, LOWER_SLOT),
                kit.trace_pruned_by_own_bin(ray, UPPER_SLOT),
            ];
            let clear = |r: &&ExitRecord| !r.is_per_bin() && clear_of_the_cutoff(&reference, r);
            for record in kit.position(ray).records.iter().filter(clear) {
                records += 1;
                missing_by_heaviest += heaviest.iter().filter(|tree| !has(tree, record)).count();
                missing_by_own_bin += own_bin.iter().filter(|tree| !has(tree, record)).count();
            }
        }
        assert!(
            records > 0,
            "the premise: the absorbing sapphire has merged records"
        );
        assert_eq!(
            missing_by_heaviest, 0,
            "a heaviest-channel tree lost a merged branch"
        );
        assert!(
            missing_by_own_bin > 0,
            "own-bin pruning lost no branch on this stone: the test cannot tell the rules apart"
        );
    });
}

/// `true` when the merged `record` comes from a reference node of at least
/// [`NEAR_CUTOFF_FACTOR`] cutoffs. `merge` exempts a lighter branch from the presence test in the
/// neighbour trees (it may just have fallen under the cutoff there), so only a record clear of
/// that band must have its branch in every tree.
fn clear_of_the_cutoff(reference: &super::build::Tree, record: &ExitRecord) -> bool {
    reference
        .leaves
        .iter()
        .find(|leaf| fold_sig(leaf.branch) == record.signature)
        .is_some_and(|leaf| {
            reference.nodes[leaf.node as usize].weight >= NEAR_CUTOFF_FACTOR * CUTOFF
        })
}

/// `true` when the bin `tree` dropped the branch of the merged `record`, or one of its ancestors,
/// under the cutoff. Merging tests presence only in the 510 and 610 nm trees, so a tree farther
/// along the comb may take another facet sequence: then it holds neither the branch nor a dropped
/// child of it, and the record's absence there is a dispersion split, not a pruning loss.
fn lost_to_pruning(
    reference: &super::build::Tree,
    record: &ExitRecord,
    tree: &super::build::Tree,
) -> bool {
    let Some(leaf) = reference
        .leaves
        .iter()
        .find(|leaf| fold_sig(leaf.branch) == record.signature)
    else {
        return false;
    };
    let mut at = leaf.node as usize;
    while let Some(info) = reference.nodes.get(at) {
        if tree
            .pruned
            .iter()
            .any(|dropped| dropped.child_sig == info.sig)
        {
            return true;
        }
        at = info.parent as usize;
    }
    false
}

mod refusal;
