//! The renderer of one capture run: built on the capture's own device, checked to run there, and
//! recording what it submitted for every scene.

use glam::Vec3;
use pleochroma::{
    optics::raytracer::Estimator,
    renderer::{
        golden_capture::observed::refuse_foreign_device,
        gpu::{
            GpuContext, GpuFrameRenderer, GpuPipelineKind,
            event_wavefront::EventWavefrontRenderer,
            frame::{FrameExecution, SortedSwitch},
        },
    },
};

use crate::{
    Pipeline,
    audit::{self, Observation},
    capture::SceneRenderer,
    scenes::SceneBundle,
};

/// The paths a renderer submitted for one scene, after the audit accepted them.
pub struct Submission {
    /// The scene's name.
    pub scene: String,
    /// The distinct paths in submission order: `megakernel`, `staged` or `event`.
    pub paths: Vec<&'static str>,
}

/// What `meta.json` records from the run itself.
pub struct Observed<'a> {
    /// The pipeline word the capture asked for.
    pub pipeline: &'a str,
    /// The stage ends the frame renderer runs with, comma-joined.
    pub stage_ends: &'a str,
    /// The adapter of the device the renderer runs on.
    pub adapter: &'a str,
    /// What was submitted, per scene.
    pub submitted: &'a [Submission],
}

/// The renderer of one capture run: exactly one of the two is set.
pub struct Renderers {
    pub megakernel: Option<GpuFrameRenderer>,
    pub event: Option<EventWavefrontRenderer>,
    /// The pipeline word the capture records (`megakernel`, `staged` or `event`).
    pub pipeline: &'static str,
    /// One entry per scene whose submission passed the audit.
    pub submitted: Vec<Submission>,
}

/// The megakernel renderer, in one dispatch (`staged` false) or with the default staged split.
/// The sorted wavefront, which `PLEOCHROMA_SORTED` would pick, is switched off so the
/// environment cannot change the pipeline of the capture; what a frame really ran is checked in
/// [`Renderers::accumulate`].
fn build_megakernel_renderer(ctx: &GpuContext, staged: bool) -> Result<GpuFrameRenderer, String> {
    let mut renderer = GpuFrameRenderer::with_context(ctx.clone())
        .map_err(|error| format!("cannot build frame renderer: {error}"))?;
    renderer.set_pipeline_kind(GpuPipelineKind::Megakernel);
    renderer.set_sorted(SortedSwitch::Off);
    if !staged {
        // An empty stage list: one megakernel dispatch, not the default staged split.
        renderer.set_stage_ends(Some(Vec::new()));
    }
    Ok(renderer)
}

impl Renderers {
    /// Builds the renderer of `pipeline` on `ctx`.
    ///
    /// # Errors
    ///
    /// The reason the frame renderer cannot be built on this device.
    pub fn build(ctx: &GpuContext, pipeline: Pipeline) -> Result<Self, String> {
        let megakernel = (pipeline != Pipeline::Event)
            .then(|| build_megakernel_renderer(ctx, pipeline == Pipeline::Staged))
            .transpose()?;
        Ok(Self {
            megakernel,
            event: (pipeline == Pipeline::Event).then(|| EventWavefrontRenderer::new(ctx.clone())),
            pipeline: match pipeline {
                Pipeline::Megakernel => "megakernel",
                Pipeline::Staged => "staged",
                Pipeline::Event => "event",
            },
            submitted: Vec::new(),
        })
    }

    /// The adapter label of the device the frames will run on, read from the renderer itself.
    ///
    /// # Errors
    ///
    /// When the renderer runs on another device than `capture`, or when there is no renderer to
    /// observe.
    pub fn bound_adapter(&self, capture: &GpuContext) -> Result<String, String> {
        if let Some(renderer) = &self.megakernel {
            let label = renderer.adapter_label();
            refuse_foreign_device(&renderer.context().device, &capture.device, label)?;
            return Ok(label.to_owned());
        }
        let Some(renderer) = &self.event else {
            return Err("no renderer was built, so no device was observed".to_owned());
        };
        let info = renderer.context().adapter.get_info();
        let label = format!("{} ({:?})", info.name, info.backend);
        refuse_foreign_device(&renderer.context().device, &capture.device, &label)?;
        Ok(label)
    }

    /// The stage ends the frame renderer runs with, comma-joined (`8,16`). Empty for one
    /// megakernel dispatch and for the event wavefront, which has no stages.
    pub fn stage_ends_text(&self) -> String {
        self.megakernel.as_ref().map_or_default(|renderer| {
            renderer
                .stage_ends()
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",")
        })
    }

    /// Renders `scene` into `accum` on whichever pipeline the run captures, then audits and
    /// records what the renderer reports.
    ///
    /// # Errors
    ///
    /// The render error, or the first difference between the submission and the request.
    pub fn accumulate(&mut self, scene: &SceneBundle, accum: &mut [Vec3]) -> Result<(), String> {
        let observation = self.render(scene, accum)?;
        self.record(scene, &observation)
    }

    /// The audit of `observation` against this run's pipeline.
    ///
    /// # Errors
    ///
    /// The first difference between the submission and the request.
    pub fn audit(&self, scene: &SceneBundle, observation: &Observation) -> Result<(), String> {
        audit::audit(self.pipeline, scene, observation)
    }

    /// Records the submission of `scene` for the manifest, only when the audit accepts it.
    ///
    /// # Errors
    ///
    /// As [`Self::audit`]; nothing is recorded then.
    pub fn record(&mut self, scene: &SceneBundle, observation: &Observation) -> Result<(), String> {
        self.audit(scene, observation)?;
        self.submitted.push(Submission {
            scene: scene.name.to_owned(),
            paths: observation.paths(),
        });
        Ok(())
    }

    /// Renders `scene` into `accum` and returns what the renderer reports it ran.
    fn render(&mut self, scene: &SceneBundle, accum: &mut [Vec3]) -> Result<Observation, String> {
        let frame_scene = scene.as_frame_scene();
        if let Some(mr) = self.megakernel.as_mut() {
            // The frame is read back with an audit of every dispatch, so a fallback to another
            // path or estimator than the one the capture records aborts it.
            let mut execution = FrameExecution::default();
            mr.accumulate_observed(
                &frame_scene,
                &[],
                scene.sample_offset,
                scene.spp,
                accum,
                &mut execution,
            )
            .map_err(|e| e.to_string())?;
            Ok(Observation::Frames(execution.chunks().to_vec()))
        } else if let Some(er) = self.event.as_mut() {
            let execution = pollster::block_on(er.accumulate_observed(
                &frame_scene,
                &[],
                scene.sample_offset,
                scene.spp,
                accum,
            ))
            .map_err(|e| e.to_string())?;
            Ok(Observation::Event(execution))
        } else {
            Err("no renderer was built, so nothing was submitted".to_owned())
        }
    }
}

impl SceneRenderer for Renderers {
    fn select_estimator(&mut self, estimator: Estimator) {
        if let Some(renderer) = self.megakernel.as_mut() {
            renderer.set_estimator(Some(estimator));
        }
        if let Some(renderer) = self.event.as_mut() {
            renderer.set_estimator(Some(estimator));
        }
    }

    fn accumulate(&mut self, scene: &SceneBundle, accum: &mut [Vec3]) -> Result<(), String> {
        Self::accumulate(self, scene, accum)
    }
}

#[cfg(test)]
mod tests;
