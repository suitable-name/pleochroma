//! What one evaluation of the view card gives, and the evaluator that computes it.
//!
//! The figures of a view are two steps: a trace of the stone, which knows no lighting, and a
//! sum of its leaves under the sky and head of the lighting. The evaluator keeps the last
//! trace, so a change of preset, light pose, map, map turn or head angle only sums again.

#[cfg(any(test, feature = "ui-harness"))]
use super::super::context::RenderContext;
use super::{super::metrics::MetricsCache, Request};
use pleochroma::{
    color::metrics::{
        FACE_GRID, FinishedStone, GemOpticalMetrics, MetricsWanted, PoseTrace,
        compute_or_reuse_pose_metrics_finished, figure_head_deg, finishes_hash, metric_sky,
        sum_pose_figures_while, trace_pose_set_cancellable,
    },
    geometry::tool::StoneGeometry,
    observation::{ObservationReason, ObservationStatus},
    optics::{materials::GemMaterial, raytracer::FacetFinish},
    render_setup::hash_geometry,
};
use pleochroma_editor::rating::caption_lighting;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// What the figures of one result were scored under, as the card names it.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewScoredUnder {
    /// The name of the lighting in a caption: that of the preset, or the file name of the map.
    pub lighting_label: String,
    /// The head shadow the figures were scored with, in degrees; `None` where they have none.
    pub head_deg: Option<f32>,
    /// Whether the figures split the light into the shares of a budget.
    pub has_budget: bool,
    /// Whether the view was rated as table-up, at the pose of the ratings.
    pub table_up: bool,
}

/// One published result of the view card: the figures and everything they belong to.
#[derive(Clone, Debug)]
pub struct ViewFigures {
    /// The request the figures answer, counted from 1; 0 before the first evaluation. A later
    /// request has a higher number.
    pub request: u64,
    /// The figures. A view that could not be measured carries the reason in their status.
    pub metrics: GemOpticalMetrics,
    /// What they were scored under; `None` before the first evaluation.
    pub scored_under: Option<Arc<ViewScoredUnder>>,
    /// The name of the material that was traced; `None` before the first evaluation.
    pub material: Option<Arc<str>>,
    /// The own material of the shown library design, as it was when the figures were asked
    /// for; `None` for every other stone, and for a row without a material of its own.
    pub own_material: Option<Arc<str>>,
    /// The identity of the stone and material the figures are of ([`stone_key_of`]); `None`
    /// before the first evaluation.
    pub stone: Option<Arc<str>>,
    /// Why the figures could not be computed; the card shows it in their place. `None` for
    /// every other result.
    pub failure: Option<Arc<str>>,
}

/// The answer to request `id` when its figures could not be computed: no figures, the title
/// of the view, and `sentence`.
pub(super) fn failed((id, table_up): (u64, bool), sentence: &str) -> ViewFigures {
    let mut metrics = NOT_YET_EVALUATED.metrics;
    metrics.status = Some(ObservationStatus::Failed(ObservationReason::SolverFailed));
    ViewFigures {
        request: id,
        metrics,
        scored_under: Some(Arc::new(ViewScoredUnder {
            lighting_label: String::new(),
            head_deg: None,
            has_budget: false,
            table_up,
        })),
        failure: Some(Arc::from(sentence)),
        ..NOT_YET_EVALUATED
    }
}

/// The identity of one stone in one material, to tie a measurement to what it was made of.
///
/// `planes_hash` is `hash_geometry` of the planes and tools, `finishes_hash` that of the facet
/// finishes (0 for a polished stone).
#[must_use]
fn stone_key(planes_hash: u64, finishes_hash: u64, material: &str) -> String {
    format!("{planes_hash:016x}:{finishes_hash:016x}:{material}")
}

/// [`stone_key`] of the stone, finishes and material themselves.
#[must_use]
pub fn stone_key_of(stone: StoneGeometry<'_>, finishes: &[FacetFinish], material: &str) -> String {
    stone_key(hash_geometry(stone), finishes_hash(finishes), material)
}

/// [`stone_key_of`] what the viewport holds now, with the material it is traced in.
#[cfg(any(test, feature = "ui-harness"))]
#[must_use]
pub fn held_stone_key(ctx: &RenderContext) -> String {
    let finishes = pleochroma::geometry::facet_finishes_with_frosted(
        &ctx.active_planes,
        ctx.switches.girdle_frosted,
        &ctx.active_frosted,
    );
    let material = ctx
        .material_override
        .as_ref()
        .map_or(ctx.material_name.as_str(), |material| {
            material.name.as_str()
        });
    stone_key_of(
        StoneGeometry {
            planes: &ctx.active_planes,
            tools: &ctx.active_tools,
        },
        &finishes,
        material,
    )
}

impl ViewFigures {
    /// Whether the figures are missing because the lighting gives white paper no light. A
    /// result without figures for any other reason is not one of these.
    #[must_use]
    pub const fn lacks_reference(&self) -> bool {
        matches!(
            self.metrics.status,
            Some(ObservationStatus::Unavailable(
                ObservationReason::MissingReference
            ))
        )
    }
}

/// The values shown before the first evaluation lands, equal to the UI's own initial state.
pub(in crate::bridge::render_thread) const NOT_YET_EVALUATED: ViewFigures = ViewFigures {
    request: 0,
    metrics: GemOpticalMetrics {
        brilliance_pct: 0.0,
        fire_index: 0.0,
        scintillation_pct: 0.0,
        windowing_pct: 0.0,
        extinction_pct: 0.0,
        doubling_arcmin: 0.0,
        aset: None,
        measured: false,
        fire_and_scintillation_measured: false,
        fire_measured: false,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        status: Some(ObservationStatus::Unavailable(
            ObservationReason::NotRequested,
        )),
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
    },
    scored_under: None,
    material: None,
    own_material: None,
    stone: None,
    failure: None,
};

/// Wraps the window's metrics callback so that each result reaches it once, and a result
/// older than the one it has already taken is dropped.
///
/// Two paths reach the window, the display cycle and the direct push. Both can bring the same
/// result, and a cycle that was still converting can land after a direct push of a newer one.
pub fn newest_only<T, M>(update: M) -> impl Fn(&T, ViewFigures) + Send + Clone + 'static
where
    T: 'static,
    M: Fn(&T, &ViewFigures) + Send + Clone + 'static,
{
    // One more than the newest request taken: zero while none is, so request 0 is taken once.
    let taken = Arc::new(AtomicU64::new(0));
    move |ui: &T, figures: ViewFigures| {
        let mark = figures.request.saturating_add(1);
        if taken.fetch_max(mark, Ordering::AcqRel) < mark {
            update(ui, &figures);
        }
    }
}

/// The last trace and what it was made from. The grid ([`FACE_GRID`]) and the set of figures
/// (all of them) are the same for every trace of the view card.
struct KeptTrace {
    planes_hash: u64,
    finishes_hash: u64,
    material: GemMaterial,
    /// The bits of the rated camera yaw and pitch.
    pose_bits: [u32; 2],
    trace: PoseTrace,
}

impl KeptTrace {
    /// Whether this is the trace of the stone, material and pose of `request`.
    fn is_for(&self, request: &Request) -> bool {
        self.planes_hash == request.planes_hash
            && self.finishes_hash == request.finishes_hash
            && self.pose_bits == pose_bits(request)
            && self.material == request.material
    }
}

/// The bits of the rated camera yaw and pitch of `request`.
const fn pose_bits(request: &Request) -> [u32; 2] {
    let [yaw, pitch, ..] = request.pose;
    [yaw.to_bits(), pitch.to_bits()]
}

/// Computes the results of the view card, keeping what the next request can reuse.
pub(super) struct Evaluator {
    /// The last result of the whole-pose entry.
    cache: Option<MetricsCache>,
    kept: Option<KeptTrace>,
    /// How often this evaluator called `trace_pose_set` (a test seam).
    #[cfg(test)]
    pub(super) traces: usize,
    /// How often it summed a kept trace (a test seam).
    #[cfg(test)]
    pub(super) sums: usize,
    /// How often it went through the whole-pose entry (a test seam).
    #[cfg(test)]
    pub(super) whole_poses: usize,
}

impl Evaluator {
    /// An evaluator with nothing kept.
    pub(super) const fn new() -> Self {
        Self {
            cache: None,
            kept: None,
            #[cfg(test)]
            traces: 0,
            #[cfg(test)]
            sums: 0,
            #[cfg(test)]
            whole_poses: 0,
        }
    }

    /// The result of `request`.
    ///
    /// The kept trace is summed where the lighting gives the figures a sky. Without one (no
    /// light on white paper) the whole-pose entry answers, which traces nothing for a light
    /// without a reference.
    #[cfg(test)]
    pub(super) fn evaluate(&mut self, request: &Request) -> ViewFigures {
        self.evaluate_while(request, &|| false)
            .expect("an uncancellable evaluation runs to completion")
    }

    pub(super) fn evaluate_while(
        &mut self,
        request: &Request,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<ViewFigures> {
        if cancelled() {
            return None;
        }
        let environment = request.environment();
        let stone = FinishedStone::new(
            StoneGeometry {
                planes: &request.planes,
                tools: &request.tools,
            },
            &request.finishes,
        );
        let metrics = if let Some((sky, head)) = metric_sky(&environment) {
            #[cfg(test)]
            {
                self.sums += 1;
            }
            let kept = self.trace(request, stone, cancelled)?;
            let metrics = sum_pose_figures_while(&kept.trace, &sky, head, cancelled)?.into_display();
            self.kept = Some(kept);
            metrics
        } else {
            #[cfg(test)]
            {
                self.whole_poses += 1;
            }
            let [yaw, pitch, ..] = request.pose;
            let mut cache = self.cache.take();
            let metrics = compute_or_reuse_pose_metrics_finished(
                &mut cache,
                stone,
                &request.material,
                yaw,
                pitch,
                environment,
            );
            if cancelled() {
                return None;
            }
            self.cache = cache;
            metrics
        };
        if cancelled() {
            return None;
        }
        let scored_under = ViewScoredUnder {
            lighting_label: if request.env_map.is_some() {
                request.env_name.to_string()
            } else {
                caption_lighting(request.lighting_preset).to_owned()
            },
            head_deg: figure_head_deg(&environment),
            has_budget: metrics.budget.is_some(),
            table_up: request.table_up,
        };
        Some(ViewFigures {
            request: request.id,
            metrics,
            scored_under: Some(Arc::new(scored_under)),
            material: Some(Arc::from(request.material.name.as_str())),
            own_material: request.own_material.clone(),
            stone: Some(Arc::from(stone_key(
                request.planes_hash,
                request.finishes_hash,
                &request.material.name,
            ))),
            failure: None,
        })
    }

    /// The trace of `request`: the kept one while stone, material and pose are the same.
    fn trace(
        &mut self,
        request: &Request,
        stone: FinishedStone<'_>,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<KeptTrace> {
        // Taken first, so a replaced trace is freed before the next one is built.
        if let Some(kept) = self.kept.take().filter(|kept| kept.is_for(request)) {
            return Some(kept);
        }
        #[cfg(test)]
        {
            self.traces += 1;
        }
        let [yaw, pitch, ..] = request.pose;
        let trace = trace_pose_set_cancellable(
            stone,
            &request.material,
            (yaw, pitch),
            FACE_GRID,
            MetricsWanted::ALL,
            cancelled,
        )?;
        Some(KeptTrace {
            planes_hash: request.planes_hash,
            finishes_hash: request.finishes_hash,
            material: request.material.clone(),
            pose_bits: pose_bits(request),
            trace,
        })
    }
}
