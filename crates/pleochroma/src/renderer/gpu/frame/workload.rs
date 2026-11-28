//! Cost identity and bounded growth for adaptive GPU dispatches.

use std::hash::{DefaultHasher, Hash, Hasher};

use crate::{
    geometry::plane::GpuFacetPlane,
    optics::raytracer::{EnvironmentSource, Estimator},
    render_setup::hash_planes,
    renderer::buffers::GpuGemMaterial,
};

use super::{GpuPipelineKind, TurnRequest, renderer::GpuFrameRenderer};

/// How many scenes' chunk timings the renderer remembers besides the current one.
const TIMING_MEMORY_SLOTS: usize = 3;

/// The chunk timing of a scene the renderer served before its current one.
pub(super) struct TimingMemory {
    key: u64,
    ns_per_tuple_ema: Option<f64>,
    measured_chunk_tuples: Option<usize>,
}

/// Includes the data that changes transport cost, even with identical geometry.
///
/// Camera motion and sample offset deliberately reuse measurements; the bounded
/// growth and short target duration limit how much one cheap view can overpredict.
pub(super) fn workload_key(
    request: &TurnRequest<'_>,
    pipeline: GpuPipelineKind,
    packed: &[GpuFacetPlane],
    material: &GpuGemMaterial,
    finishes: &[u32],
) -> u64 {
    let scene = request.scene;
    let mut hash = DefaultHasher::new();
    (
        scene.width,
        scene.height,
        scene.max_bounces,
        request.pipeline_class,
    )
        .hash(&mut hash);
    std::mem::discriminant(&pipeline).hash(&mut hash);
    hash_planes(packed).hash(&mut hash);
    bytemuck::bytes_of(material).hash(&mut hash);
    finishes.hash(&mut hash);
    match scene.environment {
        EnvironmentSource::HdrMap { map, .. } => {
            0u8.hash(&mut hash);
            // Immutable maps are shared between frames; no per-frame scan of their pixels.
            (map.id(), map.width(), map.height()).hash(&mut hash);
        }
        EnvironmentSource::Studio {
            preset,
            exposure,
            light_yaw,
            light_pitch,
            backdrop,
            surface_glare,
            head_shadow_deg,
            tray_shadow,
            tray_mirror,
        } => {
            if let Some(map) = tray_shadow {
                map.key().hash(&mut hash);
            }
            if let Some(mirror) = tray_mirror {
                // The reflection changes the cost of a frame (floor bounces); its identity is
                // the plane height and R0 bits.
                2u8.hash(&mut hash);
                mirror.plane_y().to_bits().hash(&mut hash);
                mirror.reflectance().to_bits().hash(&mut hash);
            }
            1u8.hash(&mut hash);
            std::mem::discriminant(&preset).hash(&mut hash);
            for value in [
                exposure,
                light_yaw,
                light_pitch,
                backdrop,
                surface_glare,
                head_shadow_deg,
            ] {
                value.to_bits().hash(&mut hash);
            }
        }
    }
    hash.finish()
}

impl GpuFrameRenderer {
    /// Remembers the cost identity of the frame being prepared and forgets the chunk timing when
    /// it changed. A collected sample costs more than a branching one, so the estimator the
    /// frame asks for is part of the identity (the top bit of the key).
    pub(super) fn note_workload(
        &mut self,
        request: &TurnRequest<'_>,
        packed: &[GpuFacetPlane],
        material: &GpuGemMaterial,
        finishes: &[u32],
        estimator: Estimator,
    ) {
        let collect = u64::from(estimator == Estimator::ExitCollection) << 63;
        let scene_key =
            workload_key(request, self.pipeline_kind, packed, material, finishes) ^ collect;
        if self.last_scene_key != Some(scene_key) {
            if let Some(previous) = self.last_scene_key {
                remember_timing(
                    &mut self.timing_memory,
                    TimingMemory {
                        key: previous,
                        ns_per_tuple_ema: self.ns_per_tuple_ema,
                        measured_chunk_tuples: self.measured_chunk_tuples,
                    },
                );
            }
            // A scene seen a moment ago continues from its own estimate; a new one starts cold.
            let recalled = recall_timing(&mut self.timing_memory, scene_key);
            self.ns_per_tuple_ema = recalled.as_ref().and_then(|entry| entry.ns_per_tuple_ema);
            self.measured_chunk_tuples = recalled.and_then(|entry| entry.measured_chunk_tuples);
            self.last_scene_key = Some(scene_key);
        }
    }

    /// Grow at most twice the last completed chunk's tuple count. A background-only
    /// first chunk must not immediately expand into a full-frame heavy stone dispatch.
    pub(super) fn growth_limited_pixels(&self, spp: u32, budget: usize) -> usize {
        growth_limited_pixels(self.measured_chunk_tuples, spp, budget)
    }
}

/// Stores `entry` as the most recent memory, replacing an older one of the same scene and
/// dropping the oldest beyond [`TIMING_MEMORY_SLOTS`].
fn remember_timing(memory: &mut Vec<TimingMemory>, entry: TimingMemory) {
    memory.retain(|older| older.key != entry.key);
    memory.push(entry);
    if memory.len() > TIMING_MEMORY_SLOTS {
        memory.remove(0);
    }
}

/// Takes the memory of the scene `key` out of `memory`, if it holds one.
fn recall_timing(memory: &mut Vec<TimingMemory>, key: u64) -> Option<TimingMemory> {
    let index = memory.iter().position(|entry| entry.key == key)?;
    Some(memory.remove(index))
}

fn growth_limited_pixels(measured: Option<usize>, spp: u32, budget: usize) -> usize {
    measured.map_or(budget, |tuples| {
        budget.min((tuples.saturating_mul(2) / (spp as usize).max(1)).max(1))
    })
}

#[cfg(test)]
mod tests {
    use super::{
        TIMING_MEMORY_SLOTS, TimingMemory, growth_limited_pixels, recall_timing, remember_timing,
        workload_key,
    };
    use crate::{
        optics::{
            materials::GemMaterial,
            raytracer::{Camera, EnvironmentSource, LightingPreset},
        },
        renderer::{
            buffers::GpuGemMaterial,
            env_map::{EnvRotation, EnvironmentMap},
            gpu::frame::{GpuFrameScene, GpuPipelineKind, TurnRequest},
        },
    };

    fn key(
        scene: &GpuFrameScene<'_>,
        material: &GpuGemMaterial,
        finishes: &[u32],
        pipeline: GpuPipelineKind,
    ) -> u64 {
        let request = TurnRequest {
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
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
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
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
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

    #[test]
    fn scenes_that_take_turns_keep_their_own_timing() {
        let entry = |key: u64, tuples: usize| TimingMemory {
            key,
            ns_per_tuple_ema: Some(key as f64),
            measured_chunk_tuples: Some(tuples),
        };
        let mut memory = Vec::new();
        remember_timing(&mut memory, entry(1, 100));
        remember_timing(&mut memory, entry(2, 200));
        let recalled = recall_timing(&mut memory, 1).expect("scene 1 was remembered");
        assert_eq!(recalled.measured_chunk_tuples, Some(100));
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
}
