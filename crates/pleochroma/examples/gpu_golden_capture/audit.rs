//! The audit of a capture's frames against what the capture asked for: what the renderer reports it ran is compared with the dispatch the
//! scene's material class implies, before anything is published.
//!
//! The expected dispatch is derived from `classify_material` of the scene: the staged pipeline
//! does not run a class that uses the optics tables or the tray variant, so such a scene is
//! expected on the megakernel; the event pipeline is expected to run exactly the kernel set
//! `needed_kernels` names for that class and scene (an ideal surface, as every capture scene has).

use pleochroma::renderer::{
    golden_capture::observed::{
        EventPass, ObservedChunk, refuse_unexpected_dispatch, refuse_unexpected_event_pass,
    },
    gpu::{
        event_wavefront::{EventExecution, kernel_mask, needed_kernels},
        frame::{FrameDispatch, FramePath, classify_material, material_class},
    },
};

use crate::scenes::SceneBundle;

/// What a renderer reported for one scene.
pub enum Observation {
    /// The chunks of a frame renderer.
    Frames(Vec<FrameDispatch>),
    /// The execution record of the event wavefront.
    Event(EventExecution),
}

impl Observation {
    /// The distinct paths the renderer submitted, in submission order.
    pub fn paths(&self) -> Vec<&'static str> {
        match self {
            Self::Frames(dispatches) => {
                let mut words: Vec<_> = dispatches
                    .iter()
                    .map(|dispatch| path_word(&dispatch.path))
                    .collect();
                words.dedup();
                words
            }
            Self::Event(_) => vec!["event"],
        }
    }
}

/// The word the capture names `path` with.
pub const fn path_word(path: &FramePath) -> &'static str {
    match path {
        FramePath::Megakernel => "megakernel",
        FramePath::Staged(_) => "staged",
        FramePath::Sorted => "sorted",
        FramePath::LegacyWavefront => "legacy_wavefront",
    }
}

/// Whether the staged pipeline runs `class`: not the optics tables, not the tray variant.
pub const fn staged_runs(class: u32) -> bool {
    !material_class::uses_optics_tables(class) && !material_class::uses_tray_variant(class)
}

/// Audits the chunks of a frame renderer against `pipeline`, the scene's `estimator` word and
/// the material `class`.
///
/// # Errors
///
/// The first difference between the chunks and the expected dispatch.
pub fn audit_frames(
    pipeline: &str,
    estimator: &str,
    class: u32,
    dispatches: &[FrameDispatch],
) -> Result<(), String> {
    let observed: Vec<ObservedChunk> = dispatches
        .iter()
        .map(|chunk| ObservedChunk {
            path: path_word(&chunk.path).to_owned(),
            estimator: chunk.estimator.cli_word().to_owned(),
            class: chunk.pipeline_class,
        })
        .collect();
    refuse_unexpected_dispatch(pipeline, staged_runs(class), estimator, class, &observed)
}

/// The event pass `scene` expects: every tuple, its estimator, its class and the kernel set the
/// class and scene need.
pub fn expected_event_pass(scene: &SceneBundle) -> EventPass {
    let class = classify_material(&scene.material);
    EventPass {
        tuples: u64::from(scene.width) * u64::from(scene.height) * u64::from(scene.spp),
        estimator: Some(scene.estimator.cli_word().to_owned()),
        class,
        kernel_mask: kernel_mask(&needed_kernels(class, &scene.as_frame_scene())),
    }
}

/// Audits the execution record of the event wavefront against `expected`.
///
/// # Errors
///
/// The first difference between the record and the expected pass.
pub fn audit_event(expected: &EventPass, execution: &EventExecution) -> Result<(), String> {
    let observed = EventPass {
        tuples: execution.tuples,
        estimator: execution
            .estimator
            .as_ref()
            .map(|e| e.cli_word().to_owned()),
        class: execution.pipeline_class,
        kernel_mask: execution.kernel_mask,
    };
    refuse_unexpected_event_pass(expected, &observed)
}

/// Audits what a renderer reported for `scene` against the capture's `pipeline`.
///
/// # Errors
///
/// The first difference, worded for the scene.
pub fn audit(pipeline: &str, scene: &SceneBundle, observation: &Observation) -> Result<(), String> {
    let result = match observation {
        Observation::Frames(dispatches) => audit_frames(
            pipeline,
            scene.estimator.cli_word(),
            classify_material(&scene.material),
            dispatches,
        ),
        Observation::Event(execution) if pipeline == "event" => {
            audit_event(&expected_event_pass(scene), execution)
        }
        Observation::Event(_) => Err(format!("the pipeline `{pipeline}` ran the event wavefront")),
    };
    result.map_err(|reason| format!("scene {}: {reason}", scene.name))
}

#[cfg(test)]
mod tests;
