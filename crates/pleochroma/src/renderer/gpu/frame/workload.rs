//! Cost identity and bounded growth for adaptive GPU dispatches.

use std::hash::{DefaultHasher, Hash, Hasher};

use crate::{
    geometry::plane::GpuFacetPlane,
    optics::raytracer::{EnvironmentSource, Estimator},
    render_setup::hash_planes,
    renderer::buffers::GpuGemMaterial,
};

use super::{
    GpuPipelineKind, TurnRequest, dispatch::blend_ns_per_tuple, renderer::GpuFrameRenderer,
};

/// How many scenes' chunk timings the renderer remembers besides the current one.
const TIMING_MEMORY_SLOTS: usize = 3;

/// Which identity keys the chunk timing of a renderer.
///
/// A key change forgets (or recalls) the timing, so the key decides how far one measurement
/// travels between pictures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimingKeyMode {
    /// Every input that moves the cost of a frame (planes, material, finishes, environment):
    /// the interactive default.
    #[default]
    Fine,
    /// The cost classes only (see [`coarse_workload_key`]), so a stream of different designs
    /// shares timings; a picture that takes over a timing starts at half a chunk.
    Coarse,
}

/// The chunk timing of one cost identity: the estimate, the last measured chunk, and whose it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct TimingState {
    /// Nanoseconds per (pixel, sample) tuple, `None` before the first measurement.
    pub(super) ns_per_tuple_ema: Option<f64>,
    /// Tuple count of the last measured chunk, which bounds growth.
    pub(super) measured_chunk_tuples: Option<usize>,
    /// `true` while the numbers came from another picture and the owner has measured nothing yet.
    pub(super) inherited: bool,
    /// The fine identity of the picture the numbers are for.
    pub(super) owner: Option<u64>,
}

impl TimingState {
    /// This state as seen by the picture `owner`.
    ///
    /// A picture that finds a timing measured by another one (a coarse hit, or a recalled slot
    /// of such a hit) starts at half the predicted chunk: the estimate doubles, so the time target
    /// halves, and the last measured chunk halves, so the growth cap halves. The state is then
    /// `inherited` until the owner's own first chunk is measured. A state without any timing keeps
    /// today's full-budget rule.
    fn for_picture(self, owner: Option<u64>) -> Self {
        if self.owner == owner {
            return self;
        }
        let has_timing = self.ns_per_tuple_ema.is_some() || self.measured_chunk_tuples.is_some();
        if !has_timing || self.inherited {
            return Self { owner, ..self };
        }
        Self {
            ns_per_tuple_ema: self.ns_per_tuple_ema.map(|ns| ns * 2.0),
            measured_chunk_tuples: self.measured_chunk_tuples.map(|tuples| (tuples / 2).max(1)),
            inherited: true,
            owner,
        }
    }

    /// This state after a chunk of the picture `chunk_owner` took `ns_per_tuple` for `tuples`.
    ///
    /// An inherited state ignores chunks of other pictures (they ran before the takeover) and
    /// replaces its seed with the owner's first measurement, so normal growth (twice the last
    /// chunk) starts from a real chunk. Otherwise the estimate blends as it always did.
    fn absorb(self, chunk_owner: Option<u64>, tuples: usize, ns_per_tuple: f64) -> Self {
        if self.inherited {
            if chunk_owner != self.owner {
                return self;
            }
            return Self {
                ns_per_tuple_ema: Some(ns_per_tuple),
                measured_chunk_tuples: Some(tuples),
                inherited: false,
                ..self
            };
        }
        Self {
            ns_per_tuple_ema: Some(blend_ns_per_tuple(self.ns_per_tuple_ema, ns_per_tuple)),
            measured_chunk_tuples: Some(tuples),
            ..self
        }
    }
}

/// The chunk timing of a scene the renderer served before its current one.
pub(super) struct TimingMemory {
    key: u64,
    state: TimingState,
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

/// The lighting facts of a frame that switch a kernel arm or a cost class.
///
/// Everything else about the environment (exposure, angles, backdrop, the preset's color) only
/// moves the cost a little and is left out of the coarse key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CoarseEnvironment {
    /// An HDR map (light sampling) rather than a studio rig.
    hdr: bool,
    /// The studio rig's model id (its light sampling differs by model); 0 for an HDR map.
    studio_model: u32,
    /// A Stone Shadow map is bound (the tray variant of the kernel).
    tray_shadow: bool,
    /// A Tray Reflection is bound (floor bounces).
    tray_mirror: bool,
}

impl CoarseEnvironment {
    /// The cost-relevant facts of `environment`.
    pub(super) const fn of(environment: EnvironmentSource<'_>) -> Self {
        match environment {
            EnvironmentSource::HdrMap { .. } => Self {
                hdr: true,
                studio_model: 0,
                tray_shadow: false,
                tray_mirror: false,
            },
            EnvironmentSource::Studio {
                preset,
                tray_shadow,
                tray_mirror,
                ..
            } => Self {
                hdr: false,
                studio_model: preset.model().gpu_id(),
                tray_shadow: tray_shadow.is_some(),
                tray_mirror: tray_mirror.is_some(),
            },
        }
    }
}

/// Everything [`coarse_workload_key`] reads, owned or borrowed from a prepared picture.
pub(super) struct CoarseKeyInputs<'a> {
    /// Frame width in pixels.
    pub(super) width: u32,
    /// Frame height in pixels.
    pub(super) height: u32,
    /// The bounce limit.
    pub(super) max_bounces: u32,
    /// The material class value (kind plus feature bits) the request carries.
    pub(super) pipeline_class: u32,
    /// The kernel family.
    pub(super) pipeline: GpuPipelineKind,
    /// The estimator the frame resolved to.
    pub(super) estimator: Estimator,
    /// The encoded material, read for its cost-class bits only.
    pub(super) material: &'a GpuGemMaterial,
    /// The encoded facet finishes, read for "any finish at all".
    pub(super) finishes: &'a [u32],
    /// How many concave tools the stone has.
    pub(super) tool_count: usize,
    /// The packed plane and tool count (the length of the `planes` binding).
    pub(super) plane_count: usize,
    /// The lighting facts, see [`CoarseEnvironment::of`].
    pub(super) environment: CoarseEnvironment,
}

/// The coarse cost identity of a frame: the cost classes without the exact scene.
///
/// Dropped against [`workload_key`]: the facet planes' content, the exact material constants
/// (indices, band positions, scattering strength), the pose and every lighting color or angle.
/// Kept, because each switches a kernel arm or multiplies the cost: the size, the bounce limit,
/// the material class value, the kernel family, the estimator, inclusions, scattering, zoning,
/// absorption, edge rounding, "any facet finish", tools, the plane count's power-of-two bucket,
/// HDR against studio light, the studio rig model, the tray shadow and the tray mirror.
pub(super) fn coarse_workload_key(inputs: &CoarseKeyInputs<'_>) -> u64 {
    let material = inputs.material;
    let inclusions = material.inclusions.header[0] != 0 || material.inclusions.header[1] != 0;
    let scattering = material.scattering_sigma_s > 0.0;
    let zoned = material.zones.header.zone_count != 0;
    let absorbing = material.o_ray_band_count != 0
        || material.e_ray_band_count != 0
        || (material.has_beta_ray != 0 && material.beta_ray_band_count != 0);
    let rounded_edges = material.edge_rounding_radius > 0.0;
    let finished = inputs.finishes.iter().any(|word| *word != 0);
    let plane_bucket = inputs.plane_count.max(1).ilog2();
    let collect = u64::from(inputs.estimator == Estimator::ExitCollection) << 63;
    let environment = inputs.environment;
    let mut hash = DefaultHasher::new();
    (
        inputs.width,
        inputs.height,
        inputs.max_bounces,
        inputs.pipeline_class,
    )
        .hash(&mut hash);
    std::mem::discriminant(&inputs.pipeline).hash(&mut hash);
    (
        inclusions,
        scattering,
        zoned,
        absorbing,
        rounded_edges,
        finished,
    )
        .hash(&mut hash);
    (inputs.tool_count > 0, plane_bucket).hash(&mut hash);
    (
        environment.hdr,
        environment.studio_model,
        environment.tray_shadow,
        environment.tray_mirror,
    )
        .hash(&mut hash);
    hash.finish() ^ collect
}

impl GpuFrameRenderer {
    /// Chooses which identity keys the chunk timing of every LATER picture: [`TimingKeyMode::Fine`]
    /// (the default, today's key) or [`TimingKeyMode::Coarse`] (the stream's cost classes).
    ///
    /// Switching forgets every timing, since the two modes' keys are not comparable. Call it
    /// between pictures.
    pub fn set_timing_mode(&mut self, mode: TimingKeyMode) {
        if self.timing_mode == mode {
            return;
        }
        self.timing_mode = mode;
        self.last_scene_key = None;
        self.ns_per_tuple_ema = None;
        self.measured_chunk_tuples = None;
        self.timing_owner = None;
        self.timing_inherited = false;
        self.timing_memory.clear();
    }

    /// [`Self::set_timing_mode`] with a flag: `true` for [`TimingKeyMode::Coarse`], `false` for
    /// [`TimingKeyMode::Fine`].
    pub fn set_coarse_timing(&mut self, coarse: bool) {
        self.set_timing_mode(if coarse {
            TimingKeyMode::Coarse
        } else {
            TimingKeyMode::Fine
        });
    }

    /// The mode that keys the chunk timing, see [`Self::set_timing_mode`].
    #[must_use]
    pub const fn timing_mode(&self) -> TimingKeyMode {
        self.timing_mode
    }

    /// Remembers the cost identity of the frame being prepared and forgets the chunk timing when
    /// it changed. A collected sample costs more than a branching one, so the estimator the
    /// frame asks for is part of the identity (the top bit of the key).
    ///
    /// Under the coarse key a new picture of an already timed cost class keeps the timing but
    /// starts at half a chunk (see [`TimingState::for_picture`]).
    pub(super) fn note_workload(
        &mut self,
        request: &TurnRequest<'_>,
        packed: &[GpuFacetPlane],
        material: &GpuGemMaterial,
        finishes: &[u32],
        estimator: Estimator,
    ) {
        let collect = u64::from(estimator == Estimator::ExitCollection) << 63;
        let fine_key =
            workload_key(request, self.pipeline_kind, packed, material, finishes) ^ collect;
        let scene_key = match self.timing_mode {
            TimingKeyMode::Fine => fine_key,
            TimingKeyMode::Coarse => coarse_workload_key(&CoarseKeyInputs {
                width: request.scene.width,
                height: request.scene.height,
                max_bounces: request.scene.max_bounces,
                pipeline_class: request.pipeline_class,
                pipeline: self.pipeline_kind,
                estimator,
                material,
                finishes,
                tool_count: request.tools.len(),
                plane_count: packed.len(),
                environment: CoarseEnvironment::of(request.scene.environment),
            }),
        };
        let live = TimingState {
            ns_per_tuple_ema: self.ns_per_tuple_ema,
            measured_chunk_tuples: self.measured_chunk_tuples,
            inherited: self.timing_inherited,
            owner: self.timing_owner,
        };
        let next = switch_workload(
            live,
            self.last_scene_key,
            &mut self.timing_memory,
            scene_key,
            fine_key,
        );
        self.ns_per_tuple_ema = next.ns_per_tuple_ema;
        self.measured_chunk_tuples = next.measured_chunk_tuples;
        self.timing_inherited = next.inherited;
        self.timing_owner = next.owner;
        self.last_scene_key = Some(scene_key);
    }

    /// Books a measured chunk with the scene that produced it (`chunk_key`, the picture
    /// `chunk_owner`): the live estimate when that is still the scene prepared last, otherwise the
    /// remembered slot of that scene. A chunk of a scene nobody remembers any more is dropped.
    pub(super) fn record_chunk_timing(
        &mut self,
        chunk_key: Option<u64>,
        chunk_owner: Option<u64>,
        tuples: usize,
        ns_per_tuple: f64,
    ) {
        let mut live = TimingState {
            ns_per_tuple_ema: self.ns_per_tuple_ema,
            measured_chunk_tuples: self.measured_chunk_tuples,
            inherited: self.timing_inherited,
            owner: self.timing_owner,
        };
        route_measurement(
            &mut live,
            self.last_scene_key,
            &mut self.timing_memory,
            (chunk_key, chunk_owner),
            tuples,
            ns_per_tuple,
        );
        self.ns_per_tuple_ema = live.ns_per_tuple_ema;
        self.measured_chunk_tuples = live.measured_chunk_tuples;
        self.timing_inherited = live.inherited;
    }

    /// Grow at most twice the last completed chunk's tuple count. A background-only
    /// first chunk must not immediately expand into a full-frame heavy stone dispatch.
    pub(super) fn growth_limited_pixels(&self, spp: u32, budget: usize) -> usize {
        growth_limited_pixels(self.measured_chunk_tuples, spp, budget)
    }
}

/// The timing the picture `fine_key` starts with, when the renderer moves to the scene
/// `scene_key` from `last_key` (whose timing is `live`).
///
/// A changed scene stores the old timing in `memory` and recalls the new scene's, if remembered;
/// then the picture takes the state over ([`TimingState::for_picture`]).
fn switch_workload(
    live: TimingState,
    last_key: Option<u64>,
    memory: &mut Vec<TimingMemory>,
    scene_key: u64,
    fine_key: u64,
) -> TimingState {
    let state = if last_key == Some(scene_key) {
        live
    } else {
        if let Some(previous) = last_key {
            remember_timing(
                memory,
                TimingMemory {
                    key: previous,
                    state: live,
                },
            );
        }
        // A scene seen a moment ago continues from its own estimate; a new one starts cold.
        recall_timing(memory, scene_key).map_or_else(TimingState::default, |entry| entry.state)
    };
    state.for_picture(Some(fine_key))
}

/// Books one measured chunk into `live` or into the memory slot of its scene.
///
/// `chunk` is the chunk's scene key and owning picture. It goes to `live` when its key is
/// `live_key`, else to the slot of `memory` with that key (none: dropped).
fn route_measurement(
    live: &mut TimingState,
    live_key: Option<u64>,
    memory: &mut [TimingMemory],
    chunk: (Option<u64>, Option<u64>),
    tuples: usize,
    ns_per_tuple: f64,
) {
    let (chunk_key, chunk_owner) = chunk;
    if chunk_key == live_key {
        *live = live.absorb(chunk_owner, tuples, ns_per_tuple);
    } else if let Some(entry) = memory.iter_mut().find(|entry| Some(entry.key) == chunk_key) {
        entry.state = entry.state.absorb(chunk_owner, tuples, ns_per_tuple);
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
        CoarseEnvironment, CoarseKeyInputs, TIMING_MEMORY_SLOTS, TimingMemory, TimingState,
        coarse_workload_key, growth_limited_pixels, recall_timing, remember_timing,
        route_measurement, switch_workload, workload_key,
    };
    use crate::{
        optics::{
            materials::GemMaterial,
            raytracer::{Camera, EnvironmentSource, Estimator, LightingPreset},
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

    fn inputs<'a>(
        material: &'a GpuGemMaterial,
        finishes: &'a [u32],
        environment: CoarseEnvironment,
    ) -> CoarseKeyInputs<'a> {
        CoarseKeyInputs {
            width: 160,
            height: 160,
            max_bounces: 8,
            pipeline_class: 1,
            pipeline: GpuPipelineKind::Megakernel,
            estimator: Estimator::Branching,
            material,
            finishes,
            tool_count: 0,
            plane_count: 57,
            environment,
        }
    }

    fn studio() -> CoarseEnvironment {
        CoarseEnvironment::of(LightingPreset::Daylight.studio(1.0, 0.4, 0.35))
    }

    #[test]
    fn coarse_key_changes_with_every_kept_cost_bit() {
        let base = GpuGemMaterial::encode(&GemMaterial::diamond());
        let base_key = coarse_workload_key(&inputs(&base, &[0], studio()));
        let mut inclusions = base;
        inclusions.inclusions.header[0] = 1;
        let mut scattering = base;
        scattering.scattering_sigma_s = 0.5;
        let mut zoned = base;
        zoned.zones.header.zone_count = 2;
        let mut absorbing = base;
        absorbing.o_ray_band_count = 1;
        for (name, material) in [
            ("inclusions", inclusions),
            ("scattering", scattering),
            ("zoning", zoned),
            ("absorption", absorbing),
        ] {
            assert_ne!(
                base_key,
                coarse_workload_key(&inputs(&material, &[0], studio())),
                "{name} is a cost class"
            );
        }
        let hdr = CoarseEnvironment {
            hdr: true,
            ..studio()
        };
        let shadow = CoarseEnvironment {
            tray_shadow: true,
            ..studio()
        };
        let mirror = CoarseEnvironment {
            tray_mirror: true,
            ..studio()
        };
        for (name, environment) in [
            ("hdr", hdr),
            ("tray shadow", shadow),
            ("tray mirror", mirror),
        ] {
            assert_ne!(
                base_key,
                coarse_workload_key(&inputs(&base, &[0], environment)),
                "{name} is a cost class"
            );
        }
        let mut collected = inputs(&base, &[0], studio());
        collected.estimator = Estimator::ExitCollection;
        assert_ne!(base_key, coarse_workload_key(&collected));
        let mut wavefront = inputs(&base, &[0], studio());
        wavefront.pipeline = GpuPipelineKind::Wavefront;
        assert_ne!(base_key, coarse_workload_key(&wavefront));
        let mut bounces = inputs(&base, &[0], studio());
        bounces.max_bounces = 64;
        assert_ne!(base_key, coarse_workload_key(&bounces));
        let mut sized = inputs(&base, &[0], studio());
        sized.width = 320;
        assert_ne!(base_key, coarse_workload_key(&sized));
    }

    #[test]
    fn coarse_key_ignores_planes_colors_and_exact_constants() {
        let base = GpuGemMaterial::encode(&GemMaterial::diamond());
        let base_key = coarse_workload_key(&inputs(&base, &[0], studio()));
        // Another cut with a similar facet count.
        let mut other_cut = inputs(&base, &[0], studio());
        other_cut.plane_count = 60;
        assert_eq!(base_key, coarse_workload_key(&other_cut));
        // Another lighting color and angle of the same rig.
        let other_light = CoarseEnvironment::of(LightingPreset::Daylight.studio(1.7, 0.9, 0.1));
        assert_eq!(
            base_key,
            coarse_workload_key(&inputs(&base, &[0], other_light))
        );
        // Another strength of the same scattering and absorption classes.
        let mut weak = base;
        weak.scattering_sigma_s = 0.2;
        weak.o_ray_band_count = 1;
        let mut strong = base;
        strong.scattering_sigma_s = 0.9;
        strong.scattering_g = 0.4;
        strong.o_ray_band_count = 3;
        strong.absorption_path_scale = 2.0;
        assert_eq!(
            coarse_workload_key(&inputs(&weak, &[0], studio())),
            coarse_workload_key(&inputs(&strong, &[0], studio()))
        );
        // A different finish word is the same class as long as some finish exists.
        assert_eq!(
            coarse_workload_key(&inputs(&base, &[1], studio())),
            coarse_workload_key(&inputs(&base, &[3], studio()))
        );
    }

    #[test]
    fn a_new_picture_of_a_timed_class_starts_at_half_a_chunk() {
        let budget = 10_000_000;
        let spp = 4;
        let num_pixels = 10_000_000;
        let predicted = |state: TimingState| {
            GpuFrameRenderer::next_chunk_pixels(state.ns_per_tuple_ema, budget, spp, num_pixels)
                .min(growth_limited_pixels(
                    state.measured_chunk_tuples,
                    spp,
                    budget,
                ))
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
}
