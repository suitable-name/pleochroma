//! Paired CPU observation packing measurements. Run `cargo bench --bench observation_packing`
//! from this crate. Divan reports time, allocation count, and allocated bytes per observation.
//! Each pair uses the same admitted fixture and checks bit parity before timing. One slot
//! exercises a smaller token sequence. Eight and 32 retain the fixture and vary zero padding.
//! Timing excludes solving, optical evaluation, policy execution, and cache warm-up. The
//! legacy measurement repeats the 2,406 spectral logarithms and two path-scale logarithms
//! every iteration. The reused path reads the warmed immutable material blocks.

use divan::{AllocProfiler, Bencher, black_box};
use pleochroma_ai::env::{
    GemstoneObservation, GlobalFeature, OptimizerEnv, OptimizerEnvConfig, RetargetEnv,
    RetargetEnvConfig, TIER_DIM, TierFeature, design_features::GlobalDesignFeatures, flat_len,
    material_features::MATERIAL_HEADER_DIM,
};
use pleochroma_cut_core::{BuiltinMaterials, Design, MaterialSelection};
use serde::Deserialize;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

#[derive(Clone, Copy)]
enum Task {
    Optimize,
    Retarget,
}

#[derive(Clone, Copy)]
enum Packing {
    Legacy,
    Reused,
}

fn fixture(task: Task, slots: usize) -> GemstoneObservation {
    let design = Design::concave_fixture();
    let mut observation = match task {
        Task::Optimize => OptimizerEnv::new(design, OptimizerEnvConfig::default())
            .expect("closed optimizer fixture")
            .build_observation(),
        Task::Retarget => {
            let sapphire = MaterialSelection {
                name: Some("Sapphire".to_owned()),
                ..MaterialSelection::none()
            }
            .resolve(&BuiltinMaterials);
            RetargetEnv::new(design, RetargetEnvConfig::new_with_target(sapphire))
                .expect("closed retarget fixture")
                .build_observation()
        }
    };
    observation.tiers.truncate(slots);
    assert_ne!(observation.tiers.len(), 0);
    assert!(observation.fits(slots));
    observation
}

#[derive(Deserialize)]
struct LegacyMaterial {
    values: Vec<f32>,
}

impl LegacyMaterial {
    fn token(&self) -> Vec<f32> {
        let mut token = self.values.clone();
        for index in &mut token[17..26] {
            *index /= 3.0;
        }
        token[26] = token[26].ln_1p();
        for absorption in &mut token[MATERIAL_HEADER_DIM..] {
            *absorption = absorption.ln_1p();
        }
        token
    }
}

#[derive(Deserialize)]
struct LegacyTierDesign {
    static_features: Vec<f32>,
    current_mast: f32,
    current_anchor: f32,
}

impl LegacyTierDesign {
    fn token(&self) -> Vec<f32> {
        let mut token = self.static_features.clone();
        token.resize(TIER_DIM - 26 - 2, 0.0);
        token.extend([self.current_mast, self.current_anchor]);
        token
    }
}

#[derive(Deserialize)]
struct LegacyGlobalDesign {
    features: Vec<f32>,
    current_width_ratio: f32,
}

impl LegacyGlobalDesign {
    fn token(&self) -> Vec<f32> {
        let mut token = self.features.clone();
        token.resize(GlobalDesignFeatures::FEATURE_DIM - 1, 0.0);
        token.push(self.current_width_ratio);
        token
    }
}

#[derive(Deserialize)]
struct LegacyGlobalSuffixes {
    design: LegacyGlobalDesign,
    source_material: LegacyMaterial,
    target_material: LegacyMaterial,
}

#[derive(Deserialize)]
struct LegacyTierSuffix {
    design: LegacyTierDesign,
}

#[derive(Deserialize)]
struct LegacySuffixes {
    global: LegacyGlobalSuffixes,
    tiers: Vec<LegacyTierSuffix>,
}

// The allocating packer used a vector for each prefix and each suffix, then extended a
// separate output buffer. Read the raw suffixes during setup to exercise that algorithm
// against the same capture without sharing the new normalization cache.
fn legacy_tier(feature: &TierFeature, raw: &LegacyTierSuffix) -> Vec<f32> {
    let mut token = vec![
        feature.angle_normalized,
        feature.base_angle_deg / 90.0,
        (feature.orbit_count as f32) / 32.0,
        feature.block_type,
        feature.is_pinned,
        feature.is_flat,
        feature.critical_margin_deg / 45.0,
        feature.mast,
        feature.min_angle_deg / 90.0,
        feature.max_angle_deg / 90.0,
        feature.index_frac,
        feature.azimuth_sin,
        feature.azimuth_cos,
        feature.is_mobile,
        feature.orbit_sin_2,
        feature.orbit_cos_2,
        feature.orbit_sin_4,
        feature.orbit_cos_4,
        feature.live_area_fraction,
        feature.live_centroid_x,
        feature.live_centroid_y,
        feature.live_centroid_z,
        feature.geometry_available,
        feature.constraint_kind,
        feature.relation_driven,
        feature.target_driven,
    ];
    token.extend(raw.design.token());
    token
}

fn legacy_global(feature: &GlobalFeature, raw: &LegacyGlobalSuffixes) -> Vec<f32> {
    let mut token = vec![
        feature.refractive_index,
        feature.target_refractive_index,
        feature.critical_angle_deg / 90.0,
        feature.target_critical_angle_deg / 90.0,
        feature.dispersion * 50.0,
        feature.windowing_pct / 100.0,
        feature.extinction_pct / 100.0,
        feature.tilt_brilliance_pct / 100.0,
        feature.yield_pct / 100.0,
        feature.table_pct / 100.0,
        feature.crown_to_pavilion_ratio,
        feature.min_girdle_ratio,
        feature.best_score_so_far / 100.0,
        feature.progress_ratio,
        feature.base_score / 100.0,
        feature.task_kind,
        feature.tone_lighter_loss_pct / 100.0,
        feature.tone_deeper_loss_pct / 100.0,
        feature.shape_distance_pct / 100.0,
        feature.shape_target_table_pct / 100.0,
        feature.shape_target_ratio,
        feature.shape_weight,
        feature.probe_scale_deg / 90.0,
        feature.action_step_deg / 90.0,
        feature.fidelity,
        feature.yield_available,
        feature.shape_target_available,
        feature.absorption_450,
        feature.absorption_550,
        feature.absorption_650,
        feature.absorption_path_scale,
        feature.scattering_sigma_s,
        feature.lighting_index,
        feature.tone_available,
        feature.weight_fractions[0],
        feature.weight_fractions[1],
        feature.weight_fractions[2],
        feature.weight_fractions[3],
        feature.weight_fractions[4],
        feature.weight_fractions[5],
        feature.weight_fractions[6],
    ];
    token.extend(raw.design.token());
    token.extend(raw.source_material.token());
    token.extend(raw.target_material.token());
    token.extend([
        feature.shape_table_available,
        feature.shape_ratio_available,
        feature.min_girdle_keep_ratio,
    ]);
    token
}

fn legacy_pack(observation: &GemstoneObservation, raw: &LegacySuffixes, slots: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(flat_len(slots));
    out.extend(legacy_global(&observation.global, &raw.global));
    for (tier, suffix) in observation.tiers.iter().zip(&raw.tiers) {
        out.extend(legacy_tier(tier, suffix));
    }
    out.resize(flat_len(slots), 0.0);
    out
}

fn run(bencher: Bencher, slots: usize, task: Task, packing: Packing) {
    let observation = fixture(task, slots);
    let bytes = serde_json::to_vec(&observation).unwrap();
    let raw = serde_json::from_slice::<LegacySuffixes>(&bytes).unwrap();
    let expected = legacy_pack(&observation, &raw, slots);
    let mut scratch = Vec::new();
    observation.try_flatten_into(slots, &mut scratch).unwrap();
    assert_eq!(expected.len(), scratch.len());
    assert!(
        expected
            .iter()
            .zip(&scratch)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );

    match packing {
        Packing::Legacy => bencher.bench_local(|| {
            black_box(legacy_pack(black_box(&observation), black_box(&raw), slots))
        }),
        Packing::Reused => bencher.bench_local(|| {
            black_box(&observation)
                .try_flatten_into(slots, &mut scratch)
                .unwrap();
            black_box(scratch.as_slice());
        }),
    }
}

#[divan::bench(args = [1, 8, 32])]
fn optimizer_legacy(bencher: Bencher, slots: usize) {
    run(bencher, slots, Task::Optimize, Packing::Legacy);
}

#[divan::bench(args = [1, 8, 32])]
fn optimizer_reused(bencher: Bencher, slots: usize) {
    run(bencher, slots, Task::Optimize, Packing::Reused);
}

#[divan::bench(args = [1, 8, 32])]
fn retarget_legacy(bencher: Bencher, slots: usize) {
    run(bencher, slots, Task::Retarget, Packing::Legacy);
}

#[divan::bench(args = [1, 8, 32])]
fn retarget_reused(bencher: Bencher, slots: usize) {
    run(bencher, slots, Task::Retarget, Packing::Reused);
}
