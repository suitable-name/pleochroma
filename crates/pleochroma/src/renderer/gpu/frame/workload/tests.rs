//! Tests of [`super`]: the fine workload key, the timing memory and the half-chunk takeover.

use super::{
    TIMING_MEMORY_SLOTS, TimingMemory, TimingState, growth_limited_pixels, recall_timing,
    remember_timing, route_measurement, switch_workload, workload_key,
};
use crate::{
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, LightingPreset},
    },
    renderer::{
        buffers::GpuGemMaterial,
        env_map::{EnvRotation, EnvironmentMap},
        gpu::frame::{GpuFrameRenderer, GpuFrameScene, GpuPipelineKind, TurnRequest},
    },
};

fn key(
    scene: &GpuFrameScene<'_>,
    material: &GpuGemMaterial,
    finishes: &[u32],
    pipeline: GpuPipelineKind,
) -> u64 {
    let request = TurnRequest {
        interior_extent: None,
        scene,
        tools: &[],
        pipeline_class: 1,
        sample_offset: 0,
        spp: 1,
        cancel: None,
        max_chunks: 1,
        surface: None,
        estimator: None,
    };
    workload_key(&request, pipeline, scene.planes, material, finishes)
}

#[test]
fn unchanged_geometry_does_not_hide_cost_changes() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let gem = GemMaterial::diamond();
    let encoded = GpuGemMaterial::encode(&gem);
    let mut scene = GpuFrameScene {
        camera: &camera,
        width: 64,
        height: 64,
        planes: &[],
        facet_finishes: &[],
        material: &gem,
        max_bounces: 8,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let baseline = key(&scene, &encoded, &[0], GpuPipelineKind::Megakernel);
    scene.max_bounces = 64;
    assert_ne!(
        baseline,
        key(&scene, &encoded, &[0], GpuPipelineKind::Megakernel)
    );
    scene.max_bounces = 8;
    let mut anisotropic = encoded;
    anisotropic.crystal_system = encoded.crystal_system + 1;
    assert_ne!(
        baseline,
        key(&scene, &anisotropic, &[0], GpuPipelineKind::Megakernel)
    );
    assert_ne!(
        baseline,
        key(&scene, &encoded, &[1], GpuPipelineKind::Megakernel)
    );
    assert_ne!(
        baseline,
        key(&scene, &encoded, &[0], GpuPipelineKind::Wavefront)
    );
    scene.environment = LightingPreset::Daylight.studio(1.0, 0.8, 0.35);
    assert_ne!(
        baseline,
        key(&scene, &encoded, &[0], GpuPipelineKind::Megakernel)
    );
}

/// The fine workload hash leaves the sky axis out. Fails if `workload_key` hashes the
/// axis (the turned scene then gets another hash) or stops hashing the exposure (the control).
#[test]
fn the_workload_hash_ignores_the_sky_axis() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let gem = GemMaterial::diamond();
    let encoded = GpuGemMaterial::encode(&gem);
    let tray = LightingPreset::IsoHemisphere.studio(1.0, 0.4, 0.35);
    let turned = tray.for_viewer(camera.forward);
    assert_ne!(
        turned.sky_axis(),
        tray.sky_axis(),
        "premise: the axis differs"
    );
    let hash = |environment: EnvironmentSource<'static>| {
        let scene = GpuFrameScene {
            camera: &camera,
            width: 64,
            height: 64,
            planes: &[],
            facet_finishes: &[],
            material: &gem,
            max_bounces: 8,
            environment,
        };
        key(&scene, &encoded, &[0], GpuPipelineKind::Megakernel)
    };
    assert_eq!(hash(tray), hash(turned));
    let brighter = LightingPreset::IsoHemisphere
        .studio(2.0, 0.4, 0.35)
        .for_viewer(camera.forward);
    assert_ne!(hash(turned), hash(brighter));
}

#[test]
fn distinct_maps_get_distinct_keys_even_with_equal_content() {
    fn scene_with<'a>(
        camera: &'a Camera,
        gem: &'a GemMaterial,
        map: &'a EnvironmentMap,
    ) -> GpuFrameScene<'a> {
        GpuFrameScene {
            camera,
            width: 64,
            height: 64,
            planes: &[],
            facet_finishes: &[],
            material: gem,
            max_bounces: 8,
            environment: EnvironmentSource::HdrMap {
                map,
                exposure: 1.0,
                rotation: EnvRotation::IDENTITY,
            },
        }
    }
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let gem = GemMaterial::diamond();
    let encoded = GpuGemMaterial::encode(&gem);
    let first = EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]);
    let second = EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]);
    assert_ne!(first.id(), second.id());
    let scene_with = |map| scene_with(&camera, &gem, map);
    assert_ne!(
        key(
            &scene_with(&first),
            &encoded,
            &[0],
            GpuPipelineKind::Megakernel
        ),
        key(
            &scene_with(&second),
            &encoded,
            &[0],
            GpuPipelineKind::Megakernel
        )
    );
}

fn entry(key: u64, tuples: usize) -> TimingMemory {
    TimingMemory {
        key,
        state: TimingState {
            ns_per_tuple_ema: Some(key as f64),
            measured_chunk_tuples: Some(tuples),
            inherited: false,
            owner: Some(key),
        },
    }
}

/// Scenes that take turns keep their own timing slots; the oldest is dropped beyond the
/// slot count.
#[test]
fn scenes_that_take_turns_keep_their_own_timing() {
    let mut memory = Vec::new();
    remember_timing(&mut memory, entry(1, 100));
    remember_timing(&mut memory, entry(2, 200));
    let recalled = recall_timing(&mut memory, 1).expect("scene 1 was remembered");
    assert_eq!(recalled.state.measured_chunk_tuples, Some(100));
    assert!(recall_timing(&mut memory, 1).is_none(), "taken out once");
    assert!(recall_timing(&mut memory, 9).is_none());
    // The oldest memory is dropped beyond the slots.
    for key in 10..=(10 + TIMING_MEMORY_SLOTS as u64) {
        remember_timing(&mut memory, entry(key, 1));
    }
    assert_eq!(memory.len(), TIMING_MEMORY_SLOTS);
    assert!(recall_timing(&mut memory, 2).is_none());
}

#[test]
fn growth_uses_completed_work_and_respects_smaller_budgets() {
    assert_eq!(growth_limited_pixels(None, 8, 100_000), 100_000);
    assert_eq!(growth_limited_pixels(Some(32_768), 8, 100_000), 8_192);
    assert_eq!(growth_limited_pixels(Some(32_768), 8, 100), 100);
    assert_eq!(growth_limited_pixels(Some(1), 8, 100), 1);
}

/// A chunk of a scene that is no longer live books into its own remembered slot.
#[test]
fn a_stale_chunk_updates_its_memory_slot_not_the_live_estimate() {
    // Scene 7 is live; the chunk that just drained was dispatched for scene 5, whose timing
    // sits in the memory.
    let mut live = TimingState {
        ns_per_tuple_ema: Some(100.0),
        measured_chunk_tuples: Some(1_000),
        inherited: false,
        owner: Some(7),
    };
    let before = live;
    let mut memory = vec![entry(5, 50)];
    route_measurement(
        &mut live,
        Some(7),
        &mut memory,
        (Some(5), Some(5)),
        4_000,
        300.0,
    );
    assert_eq!(live, before, "the live estimate is untouched");
    assert_eq!(memory[0].state.measured_chunk_tuples, Some(4_000));
    assert!(
        memory[0]
            .state
            .ns_per_tuple_ema
            .is_some_and(|ns| ns > 5.0 && ns < 300.0),
        "the slot blends the measurement into its own estimate"
    );
    // A chunk of a scene nobody remembers is dropped.
    route_measurement(&mut live, Some(7), &mut memory, (Some(99), None), 1, 1.0);
    assert_eq!(live, before);
    assert_eq!(memory.len(), 1);
    // A chunk of the live scene updates the live estimate.
    route_measurement(
        &mut live,
        Some(7),
        &mut memory,
        (Some(7), Some(7)),
        2_000,
        100.0,
    );
    assert_eq!(live.measured_chunk_tuples, Some(2_000));
}

/// A picture that takes a timing over starts at half a chunk, and an in-flight chunk of
/// the previous picture is not its own measurement.
#[test]
fn a_new_picture_of_a_timed_class_starts_at_half_a_chunk() {
    let budget = 10_000_000;
    let spp = 4;
    let num_pixels = 10_000_000;
    let predicted = |state: TimingState| {
        GpuFrameRenderer::next_chunk_pixels(state.ns_per_tuple_ema, budget, spp, num_pixels).min(
            growth_limited_pixels(state.measured_chunk_tuples, spp, budget),
        )
    };
    // Picture 1 measured a chunk of 125_000 pixels at 100 ns per tuple.
    let measured = TimingState {
        ns_per_tuple_ema: Some(100.0),
        measured_chunk_tuples: Some(500_000),
        inherited: false,
        owner: Some(1),
    };
    let full = predicted(measured);
    assert_eq!(full, 125_000);
    // Picture 2 of the same coarse class takes the timing over.
    let seeded = measured.for_picture(Some(2));
    assert!(seeded.inherited);
    assert_eq!(predicted(seeded), full / 2);
    // Asking again for the same picture changes nothing.
    assert_eq!(seeded.for_picture(Some(2)), seeded);
    // A chunk that picture 1 still had in flight is not picture 2's own measurement.
    assert_eq!(seeded.absorb(Some(1), 500_000, 100.0), seeded);
    // Its own first chunk (the half chunk) replaces the seed; growth is at most 2x.
    let own = seeded.absorb(Some(2), 250_000, 100.0);
    assert!(!own.inherited);
    assert_eq!(own.ns_per_tuple_ema, Some(100.0));
    assert!(growth_limited_pixels(own.measured_chunk_tuples, spp, budget) <= 2 * (full / 2));
}

#[test]
fn a_key_without_timing_keeps_the_full_budget_rule() {
    let cold = TimingState::default().for_picture(Some(3));
    assert!(!cold.inherited);
    assert_eq!(cold.owner, Some(3));
    assert_eq!(
        growth_limited_pixels(cold.measured_chunk_tuples, 4, 1_000),
        1_000
    );
    // Through the key switch as well: a new coarse key recalls nothing and starts cold.
    let mut memory = vec![entry(1, 100)];
    let state = switch_workload(TimingState::default(), None, &mut memory, 42, 42);
    assert_eq!(state.measured_chunk_tuples, None);
    assert!(!state.inherited);
}

/// Switching scenes recalls the scene's own slot, and only another picture is seeded.
#[test]
fn switching_scenes_recalls_the_slot_and_seeds_only_for_another_picture() {
    let mut memory = Vec::new();
    let first = TimingState {
        ns_per_tuple_ema: Some(80.0),
        measured_chunk_tuples: Some(400),
        inherited: false,
        owner: Some(10),
    };
    // Same coarse key 1, another picture 11: seeded.
    let seeded = switch_workload(first, Some(1), &mut memory, 1, 11);
    assert!(seeded.inherited);
    assert_eq!(seeded.measured_chunk_tuples, Some(200));
    // Move to key 2 (the picture 11 timing is remembered under key 1): a new key starts
    // cold. Moving back with picture 11 recalls its own slot unchanged.
    let other = switch_workload(seeded, Some(1), &mut memory, 2, 12);
    assert_eq!(
        other,
        TimingState {
            owner: Some(12),
            ..TimingState::default()
        }
    );
    let back = switch_workload(other, Some(2), &mut memory, 1, 11);
    assert_eq!(back, seeded, "the same picture continues from its own slot");
}
