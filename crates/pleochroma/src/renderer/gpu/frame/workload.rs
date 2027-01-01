//! Cost identity and bounded growth for adaptive GPU dispatches.

#[cfg(not(target_arch = "wasm32"))]
use std::hash::{DefaultHasher, Hash, Hasher};

#[cfg(not(target_arch = "wasm32"))]
use crate::{
    geometry::plane::GpuFacetPlane,
    optics::raytracer::{EnvironmentSource, Estimator},
    render_setup::hash_planes,
    renderer::buffers::GpuGemMaterial,
};

use super::renderer::GpuFrameRenderer;
#[cfg(not(target_arch = "wasm32"))]
use super::{GpuPipelineKind, TurnRequest, dispatch::blend_ns_per_tuple};

/// How many scenes' chunk timings the renderer remembers besides the current one.
#[cfg(not(target_arch = "wasm32"))]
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
///
/// Native only: the web build keeps no chunk timing.
#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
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
///
/// Native only: the web build keeps no chunk timing.
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct TimingMemory {
    /// The scene key the timing belongs to.
    key: u64,
    /// The timing of that scene.
    state: TimingState,
}

/// Includes the data that changes transport cost, even with identical geometry.
///
/// Camera motion and sample offset deliberately reuse measurements; the bounded
/// growth and short target duration limit how much one cheap view can overpredict.
#[cfg(not(target_arch = "wasm32"))]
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
        crate::renderer::scene_admission::effective_bounces(scene.max_bounces),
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
            // A value of the uniform: it changes no pipeline and no buffer, so it is not part
            // of the workload.
            sky_axis: _,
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
#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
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
#[cfg(not(target_arch = "wasm32"))]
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
#[cfg(not(target_arch = "wasm32"))]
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
    /// (the default, the full scene key) or [`TimingKeyMode::Coarse`] (the stream's cost classes).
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
        #[cfg(not(target_arch = "wasm32"))]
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
    /// starts at half a chunk (see [`TimingState::for_picture`]). Native only.
    #[cfg(not(target_arch = "wasm32"))]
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
                max_bounces: crate::renderer::scene_admission::effective_bounces(
                    request.scene.max_bounces,
                ),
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
    ///
    /// When a chunk wait outran the first bound since the last booking, the estimate that sized
    /// the chunk is forgotten instead and the measurement, which holds the wait, is not blended.
    /// Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn record_chunk_timing(
        &mut self,
        chunk_key: Option<u64>,
        chunk_owner: Option<u64>,
        tuples: usize,
        ns_per_tuple: f64,
    ) {
        if self.slow_chunk.take_outran() {
            self.ns_per_tuple_ema = None;
            self.measured_chunk_tuples = None;
            self.timing_inherited = false;
            return;
        }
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
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn growth_limited_pixels(&self, spp: u32, budget: usize) -> usize {
        growth_limited_pixels(self.measured_chunk_tuples, spp, budget)
    }
}

/// The timing the picture `fine_key` starts with, when the renderer moves to the scene
/// `scene_key` from `last_key` (whose timing is `live`).
///
/// A changed scene stores the old timing in `memory` and recalls the new scene's, if remembered;
/// then the picture takes the state over ([`TimingState::for_picture`]).
#[cfg(not(target_arch = "wasm32"))]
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
#[cfg(not(target_arch = "wasm32"))]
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
#[cfg(not(target_arch = "wasm32"))]
fn remember_timing(memory: &mut Vec<TimingMemory>, entry: TimingMemory) {
    memory.retain(|older| older.key != entry.key);
    memory.push(entry);
    if memory.len() > TIMING_MEMORY_SLOTS {
        memory.remove(0);
    }
}

/// Takes the memory of the scene `key` out of `memory`, if it holds one.
#[cfg(not(target_arch = "wasm32"))]
fn recall_timing(memory: &mut Vec<TimingMemory>, key: u64) -> Option<TimingMemory> {
    let index = memory.iter().position(|entry| entry.key == key)?;
    Some(memory.remove(index))
}

#[cfg(not(target_arch = "wasm32"))]
fn growth_limited_pixels(measured: Option<usize>, spp: u32, budget: usize) -> usize {
    measured.map_or(budget, |tuples| {
        budget.min((tuples.saturating_mul(2) / (spp as usize).max(1)).max(1))
    })
}

#[cfg(test)]
mod coarse_tests;

#[cfg(test)]
mod tests;
