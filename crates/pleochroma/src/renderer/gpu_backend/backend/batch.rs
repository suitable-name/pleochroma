//! [`GpuBackend::try_accumulate_batch_cancellable`]: many pictures through one renderer turn
//! stream.

use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    DECLINE_BATCH_ENDED, DECLINE_BATCH_WITH_LIMITS, DECLINE_DEVICE_LOST, DECLINE_NO_ADAPTER,
    GpuBackend,
    batch_output::{BatchOutput, call_callback},
    check_one_entry_per_pixel,
};
use crate::{
    optics::raytracer::FrameSolveReport,
    renderer::{
        buffers::GpuSurfaceScene,
        gpu::{
            GpuFrameScene,
            frame::{
                TurnRequest, check_sample_count, classify_material, error_reason, material_class,
            },
        },
        gpu_backend::{GpuAccumulate, GpuBatchItem, admission},
    },
};

fn admit_picture(
    item: &GpuBatchItem<'_>,
    scene: &GpuFrameScene<'_>,
) -> Result<admission::GpuSceneAdmission, &'static str> {
    admission::check_sample_range(item.first_sample, item.samples)
        .map_err(admission::GpuSceneDecline::message)?;
    let accepted = admission::admit(
        scene,
        item.tools,
        item.surface,
        item.scene.interior_extent.as_ref(),
    )
    .map_err(admission::GpuSceneDecline::message)?;
    check_sample_count(item.samples).map_err(|error| error_reason(&error))?;
    check_one_entry_per_pixel(item.out.len(), scene.width, scene.height)
        .map_err(crate::renderer::scene_admission::SceneError::message)?;
    Ok(accepted)
}

fn report_without_batch(
    on_done: &mut dyn FnMut(usize, GpuAccumulate, FrameSolveReport),
    outcomes: impl Iterator<Item = GpuAccumulate>,
) {
    let mut panic = None;
    for (index, outcome) in outcomes.enumerate() {
        call_callback(
            on_done,
            index,
            (outcome, FrameSolveReport::default()),
            &mut panic,
        );
    }
    if let Some(payload) = panic {
        std::panic::resume_unwind(payload);
    }
}

impl GpuBackend {
    /// Traces every item of `items` through one stream of GPU chunks, keeping the queue fed
    /// across picture boundaries. Calls `on_done(index, outcome, lost)` as each picture finishes,
    /// in input order. `lost` is what that picture, and no other, lost to crystal boundary
    /// solves; it is empty for a picture that is not [`GpuAccumulate::Done`].
    ///
    /// Each item's result is bit-identical to [`Self::try_accumulate_cancellable`] on that
    /// item alone: samples go into a zeroed scratch and are added into `out` only on
    /// [`GpuAccumulate::Done`]. Declines follow the single-picture rules per item: a device
    /// loss declines every unreported picture, and an unsupported material or environment
    /// declines only its own. `cancel` reports the first unfinished picture and all later
    /// ones as `Cancelled`; finished pictures stay `Done`. Afterwards the renderer is idle
    /// and reusable.
    ///
    /// The chunk stream is described in the parent module's "Batches" section. The batch
    /// yields the renderer turn after `CHUNKS_PER_TURN` chunks when another request is
    /// waiting. Ordered callbacks run after releasing the turn and draining its queued chunks.
    /// A callback can start a nested render. If a callback panics, the batch reports remaining
    /// outcomes and resumes unwinding with the first panic.
    ///
    /// An item whose `out.len()` is not `scene.width * scene.height` is reported through
    /// `on_done` as [`GpuAccumulate::Declined`] with the `SceneError::Buffer` message (the
    /// batch preflight carries messages), its `out` untouched; the other items still render.
    ///
    /// # Panics
    ///
    /// Panics if a callback panics.
    pub fn try_accumulate_batch_cancellable(
        &self,
        items: &mut [GpuBatchItem<'_>],
        cancel: &AtomicBool,
        on_done: &mut dyn FnMut(usize, GpuAccumulate, FrameSolveReport),
    ) {
        let count = items.len();
        if self.configured_limits().is_some() {
            report_without_batch(
                on_done,
                std::iter::repeat_n(GpuAccumulate::Declined(DECLINE_BATCH_WITH_LIMITS), count),
            );
            return;
        }
        let scenes: Vec<_> = items.iter().map(|item| item.scene.frame()).collect();
        let admissions: Vec<_> = items
            .iter()
            .zip(&scenes)
            .map(|(item, scene)| admit_picture(item, scene))
            .collect();
        let usable = (!self.lost.load(Ordering::Acquire) || self.try_recover())
            .then_some(self.renderer.as_ref())
            .flatten();
        let Some(mutex) = usable else {
            let reason = if self.renderer.is_some() {
                DECLINE_DEVICE_LOST
            } else {
                DECLINE_NO_ADAPTER
            };
            report_without_batch(
                on_done,
                admissions.into_iter().map(|admission| {
                    let reason = if reason == DECLINE_DEVICE_LOST {
                        reason
                    } else {
                        admission.err().unwrap_or(reason)
                    };
                    GpuAccumulate::Declined(reason)
                }),
            );
            return;
        };

        // A batch with no admitted picture has nothing to trace: it never takes the renderer.
        // A cancelled one still ends in the stream, which reports the cancel.
        if !cancel.load(Ordering::Acquire) && admissions.iter().all(Result::is_err) {
            report_without_batch(
                on_done,
                admissions
                    .into_iter()
                    .filter_map(Result::err)
                    .map(GpuAccumulate::Declined),
            );
            return;
        }

        let surfaces: Vec<_> = items
            .iter()
            .zip(&admissions)
            .map(|(item, admission)| {
                admission.as_ref().ok()?;
                let mut surface = item.surface;
                let facets = item.scene.planes.len() + item.tools.len();
                surface.facet_surfaces =
                    &surface.facet_surfaces[..surface.facet_surfaces.len().min(facets)];
                (!surface.is_ideal()).then(|| GpuSurfaceScene::from_scene(&surface))
            })
            .collect();
        let declines = admissions
            .iter()
            .map(|admission| admission.as_ref().err().copied())
            .collect();
        let requests: Vec<TurnRequest<'_>> = scenes
            .iter()
            .zip(items.iter())
            .zip(&surfaces)
            .zip(admissions)
            .map(|(((scene, item), surface), admission)| TurnRequest {
                scene,
                tools: item.tools,
                pipeline_class: admission.as_ref().map_or(material_class::GENERIC, |_| {
                    classify_material(scene.material)
                }),
                sample_offset: item.first_sample,
                spp: item.samples,
                cancel: Some(cancel),
                max_chunks: usize::MAX,
                surface: surface.as_ref(),
                estimator: item.scene.estimator,
                interior_extent: admission.ok().and_then(|accepted| accepted.extent),
            })
            .collect();

        let mut output = BatchOutput {
            items,
            scratches: vec![Vec::new(); count],
            on_done,
            reported: 0,
            scratch_bytes: 0,
            callback_panic: None,
        };
        self.run_batch(mutex, &requests, declines, &mut output);
        // Normally every picture was reported by now; this only catches a path that ended
        // the stream early, so no `on_done` is ever missing.
        output.finish_rest(self, GpuAccumulate::Declined(DECLINE_BATCH_ENDED));
        if let Some(payload) = output.callback_panic {
            std::panic::resume_unwind(payload);
        }
    }
}
