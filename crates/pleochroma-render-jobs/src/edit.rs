//! Editing a render job: one [`JobEdit`] says what changes, and the rules say what the change
//! does to the job's progress.
//!
//! A job can be edited in every state but `Running` ([`edit_rule`]): a queued or paused job
//! is saved where it stands, a failed, done or cancelled one goes back in the queue.
//!
//! Pure functions over [`RenderJobFile`], so the rules are tested without a window or a
//! database. The app builds the edit from the dialog, asks [`JobEdit::apply`] for the new job
//! and [`edit_rule`] for what saving does to the row.

use crate::state::JobState;
#[cfg(feature = "files")]
use crate::{
    ComputeChoice, TransferChoice, format_for,
    job::{
        JobColorSpace, JobKind, MAX_FRAMES, MAX_TILT_AXES, MetricCurvesData, OverlaySelection,
        RenderJobFile, TILT_CURVES_FIGURE_MODEL, TiltVideoJob,
    },
    tilt,
};
#[cfg(feature = "files")]
use pleochroma::optics::{
    fluorescence::Fluorescence, materials::GemMaterial, zoning::ZonedAbsorption,
};
#[cfg(feature = "files")]
use pleochroma_net::scene::material_inclusions::MaterialInclusions;
use std::fmt;
#[cfg(feature = "files")]
use std::path::{Path, PathBuf};

/// The inclusion record a job keeps for `record`.
///
/// An empty record (no families, no structure) means "none".
#[cfg(feature = "files")]
fn inclusions_or_none(record: &MaterialInclusions) -> Option<MaterialInclusions> {
    (!record.families.is_empty() || record.structure.is_some()).then(|| record.clone())
}

/// A new material for a job, with the color zones the stone has under it.
///
/// A material change always states its zones: [`Self::zoning`] replaces the job's zones, and
/// `None` removes them, so the zones of the previous material never stay on the new one. The
/// material itself must not carry zones (`GemMaterial::zoning`); they go here. Applying it also
/// sets the material's name in the job's design record.
#[cfg(feature = "files")]
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialEdit {
    /// The material, already re-resolved for the job.
    pub material: GemMaterial,
    /// The color zones of the new material; `None` for one color throughout.
    pub zoning: Option<ZonedAbsorption>,
}

/// One edit of a job. Every field `None` keeps the job as it is.
#[cfg(feature = "files")]
#[derive(Debug, Clone, Default)]
pub struct JobEdit {
    /// Which computers render.
    pub target: Option<ComputeChoice>,
    /// What a remote worker sends back.
    pub transfer: Option<TransferChoice>,
    /// The picture size in pixels, width and height.
    pub size: Option<(u32, u32)>,
    /// Samples per pixel. Refused for a Ray-Traced job, whose samples follow the taps.
    pub samples_per_pixel: Option<u32>,
    /// The bounce limit.
    pub max_bounces: Option<u32>,
    /// The color space of the picture or the frames.
    pub color_space: Option<JobColorSpace>,
    /// The anti-aliasing tap count of a Ray-Traced job (1, 4, 8 or 16).
    pub ray_taps: Option<u32>,
    /// The fire switch of a Ray-Traced job.
    pub ray_fire: Option<bool>,
    /// Video: frames per second.
    pub fps: Option<u32>,
    /// Video: whether the frames stay on disk.
    pub keep_frames: Option<bool>,
    /// Video: the video name, which is part of the frame folder.
    pub video_name: Option<String>,
    /// Video: the sweep as start, end and step, in degrees.
    pub sweep: Option<(f64, f64, f64)>,
    /// Video: the tilt axes in order, at least one.
    pub axes: Option<Vec<u32>>,
    /// Video: which overlays are drawn.
    pub overlay: Option<OverlaySelection>,
    /// Video: one measured curve set per axis, in the order of the axes.
    pub curves: Option<Vec<MetricCurvesData>>,
    /// Video: the figure model [`Self::curves`] were measured with; read only with them. The
    /// default, 0, is no model, so curves without one are refused.
    pub curves_model: u32,
    /// The output: the picture file, or the frame folder of a video.
    pub output: Option<PathBuf>,
    /// The one-line name in the job list.
    pub label: Option<String>,
    /// The material and the color zones under it, already re-resolved for the job. `Some` with
    /// no zones removes the job's zones.
    pub material: Option<MaterialEdit>,
    /// The inclusions the material carries, which the scene's effects record.
    pub effects_material_inclusions: Option<MaterialInclusions>,
    /// The emitters of the material's physics-color recipe.
    pub fluorescence: Option<Fluorescence>,
    /// The new place of the job's HDR map (Locate HDR Map).
    pub hdr_path: Option<PathBuf>,
}

/// Why an edit cannot be applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditRefusal {
    /// The job is running.
    Running,
    /// The edit needs measured tilt curves and carries none.
    CurvesMissing,
    /// The edited job breaks a rule; the sentence says which.
    Invalid(String),
}

impl EditRefusal {
    /// The sentence that refuses to change a job while it renders. The one text of it: the
    /// display of [`Self::Running`], and every place that refuses a running job.
    pub const RUNNING_SENTENCE: &'static str = "This job is rendering. Pause it first.";
}

impl fmt::Display for EditRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Running => f.write_str(Self::RUNNING_SENTENCE),
            Self::CurvesMissing => write!(
                f,
                "The tilt curves of this stone have not been measured yet."
            ),
            Self::Invalid(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for EditRefusal {}

/// What saving an edit does to a job's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditMode {
    /// The job is saved where it stands.
    InPlace,
    /// A failed job: a change that is more than a label or name puts it back in the queue and
    /// keeps its finished frames (like Resume). Applies only when
    /// [`JobEdit::only_label_or_name`] is false.
    KeepFramesRequeue,
    /// A done or cancelled job: a change that is more than a label or name asks "Render this job
    /// again?" first.
    RequeueWithConfirm,
}

/// What saving an edit does to a job in `state`, or why it cannot be edited.
///
/// # Errors
///
/// [`EditRefusal::Running`] for a running job.
pub const fn edit_rule(state: JobState) -> Result<EditMode, EditRefusal> {
    match state {
        JobState::Queued | JobState::Paused => Ok(EditMode::InPlace),
        JobState::Failed => Ok(EditMode::KeepFramesRequeue),
        JobState::Done | JobState::Cancelled => Ok(EditMode::RequeueWithConfirm),
        JobState::Running => Err(EditRefusal::Running),
    }
}

/// The answer to the three-button question of a done or cancelled job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requeue {
    /// The question was not asked yet.
    NotAsked,
    /// Store the choice and keep the state.
    SaveOnly,
    /// Put the job back in the queue and render it from the start.
    RenderAgain,
}

/// What a save writes besides the job itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavePlan {
    /// The state the row gets; `None` keeps it.
    pub new_state: Option<JobState>,
    /// Whether the finished frames and the result are cleared.
    pub reset_progress: bool,
}

/// What the Save table says for one edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Write the row like this.
    Write(SavePlan),
    /// Ask "Render this job again?" first.
    Ask,
}

/// The Save table of an edit: what saving does to the row.
///
/// `only_label` says that nothing but a label or a name changed, `resets` that the finished
/// frames are discarded whatever is answered.
#[must_use]
pub const fn decide(mode: EditMode, only_label: bool, resets: bool, requeue: Requeue) -> Decision {
    let queued = Some(JobState::Queued);
    if resets {
        return Decision::Write(SavePlan {
            new_state: match mode {
                EditMode::InPlace => None,
                EditMode::KeepFramesRequeue | EditMode::RequeueWithConfirm => queued,
            },
            reset_progress: true,
        });
    }
    if only_label {
        return Decision::Write(SavePlan {
            new_state: None,
            reset_progress: false,
        });
    }
    match mode {
        EditMode::InPlace => Decision::Write(SavePlan {
            new_state: None,
            reset_progress: false,
        }),
        EditMode::KeepFramesRequeue => Decision::Write(SavePlan {
            new_state: queued,
            reset_progress: false,
        }),
        EditMode::RequeueWithConfirm => match requeue {
            Requeue::NotAsked => Decision::Ask,
            Requeue::SaveOnly => Decision::Write(SavePlan {
                new_state: None,
                reset_progress: false,
            }),
            Requeue::RenderAgain => Decision::Write(SavePlan {
                new_state: queued,
                reset_progress: true,
            }),
        },
    }
}

/// The label of a job after an edit.
///
/// The label is rebuilt only while it still equals the automatic label of the job before the
/// edit; a typed label stays.
#[must_use]
pub fn label_after_edit(current: &str, automatic_before: &str, automatic_after: &str) -> String {
    if current == automatic_before {
        automatic_after.to_string()
    } else {
        current.to_string()
    }
}

#[cfg(feature = "files")]
fn invalid(message: &str) -> EditRefusal {
    EditRefusal::Invalid(message.to_string())
}

/// The text of `path` for the job file ([`crate::paths::path_text`]), as a refusal.
#[cfg(feature = "files")]
fn path_text(path: &Path) -> Result<String, EditRefusal> {
    crate::paths::path_text(path).map_err(EditRefusal::Invalid)
}

/// The curve sets of a video in axis order: the first axis, then the further ones.
#[cfg(feature = "files")]
fn curve_sets(video: &TiltVideoJob) -> Vec<&MetricCurvesData> {
    video.curves.iter().chain(&video.more_curves).collect()
}

#[cfg(feature = "files")]
impl JobEdit {
    /// The edited job, validated as a stored job ([`RenderJobFile::validate_stored`]): an edit
    /// that leaves stale tilt curves alone passes them through. The token and the format version never change by hand: the
    /// format is recomputed from the edited job.
    ///
    /// # Errors
    ///
    /// [`EditRefusal::CurvesMissing`] when [`Self::needs_curves`] holds and `curves` is `None`,
    /// and [`EditRefusal::Invalid`] with one sentence when a field does not fit the job or the
    /// edited job breaks a rule of `validate_stored()`.
    pub fn apply(&self, job: &RenderJobFile) -> Result<RenderJobFile, EditRefusal> {
        let mut out = job.clone();
        self.apply_compute_and_picture(&mut out)?;
        self.apply_ray(&mut out)?;
        self.apply_video(job, &mut out)?;
        self.apply_material(&mut out)?;
        out.normalise_engine();
        out.format = format_for(&out);
        out.validate_stored()
            .map_err(|error| EditRefusal::Invalid(error.to_string()))?;
        Ok(out)
    }

    /// Whether the edit changes the picture or the frames, against the job as it was.
    ///
    /// A field set to the value the job already has changes nothing. Compute, transfer, label,
    /// output, frame rate, keep frames and the HDR map's place are not pixels.
    #[must_use]
    pub fn changes_pixels(&self, before: &RenderJobFile) -> bool {
        self.changes_picture_fields(before)
            || self.changes_video_fields(before)
            || self.changes_material_fields(before)
    }

    /// [`Self::changes_pixels`], or a tilt video whose frame folder changed (a new output or a
    /// new video name).
    #[must_use]
    pub fn resets_progress(&self, before: &RenderJobFile) -> bool {
        if self.changes_pixels(before) {
            return true;
        }
        before.video().is_some_and(|video| {
            self.video_name
                .as_ref()
                .is_some_and(|name| *name != video.video_name)
                || self
                    .output
                    .as_ref()
                    .is_some_and(|path| path.to_str() != Some(before.output.as_str()))
        })
    }

    /// Whether the edit holds nothing but a label and an output name or place.
    ///
    /// A video name is not a name in this sense: it is part of the frame folder.
    #[must_use]
    pub const fn only_label_or_name(&self) -> bool {
        self.target.is_none()
            && self.transfer.is_none()
            && self.size.is_none()
            && self.samples_per_pixel.is_none()
            && self.max_bounces.is_none()
            && self.color_space.is_none()
            && self.ray_taps.is_none()
            && self.ray_fire.is_none()
            && !self.has_video_fields()
            && self.material.is_none()
            && self.effects_material_inclusions.is_none()
            && self.fluorescence.is_none()
            && self.hdr_path.is_none()
    }

    /// Whether the edit cannot do without new curves: an overlay is on afterwards, and the
    /// material or the axes changed or the job holds a number of curve sets that is not one for
    /// each axis. Stale curves are not a reason: the run measures them.
    #[must_use]
    pub fn needs_curves(&self, before: &RenderJobFile) -> bool {
        let Some(video) = before.video() else {
            return false;
        };
        if self.overlay.unwrap_or(video.overlay).count() == 0 {
            return false;
        }
        self.cannot_keep_curves(before, video)
    }

    /// Whether the job's curve sets are not those of the edited video, stale or not.
    fn cannot_keep_curves(&self, before: &RenderJobFile, video: &TiltVideoJob) -> bool {
        let material_changed = self
            .material
            .as_ref()
            .is_some_and(|edit| edit.material != before.scene.material);
        let axes_changed = self
            .axes
            .as_ref()
            .is_some_and(|axes| !axes.iter().copied().eq(video.axes_iter()));
        let axis_count = video.axes_iter().count();
        material_changed || axes_changed || curve_sets(video).len() != axis_count
    }

    const fn has_video_fields(&self) -> bool {
        self.fps.is_some()
            || self.keep_frames.is_some()
            || self.video_name.is_some()
            || self.sweep.is_some()
            || self.axes.is_some()
            || self.overlay.is_some()
            || self.curves.is_some()
    }

    fn changes_picture_fields(&self, before: &RenderJobFile) -> bool {
        self.size
            .is_some_and(|size| size != (before.scene.width, before.scene.height))
            || self
                .samples_per_pixel
                .is_some_and(|samples| samples != before.samples_per_pixel())
            || self
                .max_bounces
                .is_some_and(|bounces| bounces != before.scene.max_bounces)
            || self
                .color_space
                .is_some_and(|space| space != before.color_space())
            || self
                .ray_taps
                .is_some_and(|taps| taps != u32::from(before.engine.ray.aa_taps))
            || self
                .ray_fire
                .is_some_and(|fire| fire != before.engine.ray.fire)
    }

    fn changes_video_fields(&self, before: &RenderJobFile) -> bool {
        let Some(video) = before.video() else {
            return false;
        };
        self.sweep
            .is_some_and(|sweep| sweep != (video.start_deg, video.end_deg, video.step_deg))
            || self
                .axes
                .as_ref()
                .is_some_and(|axes| !axes.iter().copied().eq(video.axes_iter()))
            || self.overlay.is_some_and(|overlay| overlay != video.overlay)
            || self.curves.as_ref().is_some_and(|curves| {
                let held = curve_sets(video);
                curves.len() != held.len() || curves.iter().zip(held).any(|(new, old)| new != old)
            })
    }

    fn changes_material_fields(&self, before: &RenderJobFile) -> bool {
        self.material.as_ref().is_some_and(|edit| {
            edit.material != before.scene.material || edit.zoning != before.zoning
        }) || self
            .effects_material_inclusions
            .as_ref()
            .is_some_and(|record| {
                before.scene.effects.material_inclusions != inclusions_or_none(record)
            })
            || self
                .fluorescence
                .as_ref()
                .is_some_and(|fluorescence| *fluorescence != before.scene.fluorescence)
    }

    fn apply_compute_and_picture(&self, job: &mut RenderJobFile) -> Result<(), EditRefusal> {
        if let Some(target) = self.target {
            job.compute.target = target;
        }
        if let Some(transfer) = self.transfer {
            job.compute.transfer = transfer;
        }
        if let Some((width, height)) = self.size {
            job.scene.width = width;
            job.scene.height = height;
        }
        if let Some(bounces) = self.max_bounces {
            job.scene.max_bounces = bounces;
        }
        if let Some(space) = self.color_space {
            job.set_color_space(space);
        }
        if let Some(label) = &self.label {
            job.label.clone_from(label);
        }
        if let Some(path) = &self.output {
            job.output = path_text(path)?;
        }
        if let Some(path) = &self.hdr_path {
            let text = path_text(path)?;
            let source = job
                .hdr
                .as_mut()
                .ok_or_else(|| invalid("This job is not lit by an HDR map."))?;
            source.path = text;
        }
        Ok(())
    }

    /// Samples for a Path-Traced job; taps and fire for a Ray-Traced one. The samples of a
    /// Ray-Traced job follow its taps.
    fn apply_ray(&self, job: &mut RenderJobFile) -> Result<(), EditRefusal> {
        if job.engine.is_ray() {
            if self.samples_per_pixel.is_some() {
                return Err(invalid(
                    "A Ray-Traced job takes its samples from the anti-aliasing taps.",
                ));
            }
            if let Some(taps) = self.ray_taps {
                let taps = u8::try_from(taps)
                    .ok()
                    .filter(|taps| pleochroma::renderer::engine::AA_TAP_CHOICES.contains(taps))
                    .ok_or_else(|| {
                        invalid("Ray-Traced anti-aliasing must be 1, 4, 8 or 16 taps.")
                    })?;
                job.engine.ray.aa_taps = taps;
                job.scene.engine.ray.aa_taps = taps;
                job.set_samples_per_pixel(u32::from(taps));
            }
            if let Some(fire) = self.ray_fire {
                job.engine.ray.fire = fire;
                job.scene.engine.ray.fire = fire;
            }
            return Ok(());
        }
        if self.ray_taps.is_some() || self.ray_fire.is_some() {
            return Err(invalid(
                "Taps and fire belong to Ray-Traced jobs; this job is Path-Traced.",
            ));
        }
        if let Some(samples) = self.samples_per_pixel {
            job.set_samples_per_pixel(samples);
        }
        Ok(())
    }

    fn apply_video(
        &self,
        before: &RenderJobFile,
        job: &mut RenderJobFile,
    ) -> Result<(), EditRefusal> {
        let JobKind::TiltVideo(video) = &mut job.kind else {
            return if self.has_video_fields() {
                Err(invalid("Tilt video settings do not apply to a still."))
            } else {
                Ok(())
            };
        };
        if let Some(fps) = self.fps {
            video.fps = fps;
        }
        if let Some(keep) = self.keep_frames {
            video.keep_frames = keep;
        }
        if let Some(name) = &self.video_name {
            video.video_name.clone_from(name);
        }
        if let Some((start, end, step)) = self.sweep {
            video.start_deg = start;
            video.end_deg = end;
            video.step_deg = step;
        }
        if let Some(axes) = &self.axes {
            let (first, rest) = axes
                .split_first()
                .ok_or_else(|| invalid("A tilt video needs at least one axis."))?;
            video.axis_index = *first;
            video.more_axes = rest.to_vec();
        }
        if self.sweep.is_some() || self.axes.is_some() {
            let axes: Vec<u32> = video.axes_iter().collect();
            let per_axis = tilt::frame_count(video.start_deg, video.end_deg, video.step_deg);
            if per_axis == 0 {
                return Err(invalid("The tilt sweep has no frames."));
            }
            // Bounded before counting, so a hostile step or a long axis list cannot make the
            // count itself run for ever.
            if !u32::try_from(per_axis).is_ok_and(|frames| frames <= MAX_FRAMES) {
                return Err(invalid(&format!(
                    "A tilt sweep holds at most {MAX_FRAMES} frames for each axis."
                )));
            }
            if axes.len() > MAX_TILT_AXES {
                return Err(invalid(&format!(
                    "A tilt video has at most {MAX_TILT_AXES} axes."
                )));
            }
            let count = tilt::pose_count(&axes, video.start_deg, video.end_deg, video.step_deg);
            video.total_frames = u32::try_from(count).unwrap_or(u32::MAX);
        }
        if let Some(overlay) = self.overlay {
            video.overlay = overlay;
        }
        self.apply_curves(before, video)
    }

    fn apply_curves(
        &self,
        before: &RenderJobFile,
        video: &mut TiltVideoJob,
    ) -> Result<(), EditRefusal> {
        if video.overlay.count() == 0 {
            if self.overlay.is_some() || self.curves.is_some() {
                video.set_curves(Vec::new(), TILT_CURVES_FIGURE_MODEL);
            }
            return Ok(());
        }
        let Some(curves) = &self.curves else {
            let missing = before
                .video()
                .is_some_and(|held| self.cannot_keep_curves(before, held));
            return if missing {
                Err(EditRefusal::CurvesMissing)
            } else {
                Ok(())
            };
        };
        if curves.len() != video.axes_iter().count() {
            return Err(invalid("The tilt curves must be one set for each axis."));
        }
        video.set_curves(curves.clone(), self.curves_model);
        Ok(())
    }

    fn apply_material(&self, job: &mut RenderJobFile) -> Result<(), EditRefusal> {
        if let Some(edit) = &self.material {
            job.scene.material = edit.material.clone();
            job.zoning.clone_from(&edit.zoning);
            job.design.material.clone_from(&edit.material.name);
        }
        if let Some(record) = &self.effects_material_inclusions {
            // An empty record (no families, no structure) is how a material change says
            // "the new material has no inclusions".
            job.scene.effects.material_inclusions = inclusions_or_none(record);
        }
        if let Some(fluorescence) = &self.fluorescence {
            job.scene.fluorescence = fluorescence.clone();
        }
        // The inclusions the material itself carries travel in the effects, checked above.
        job.move_material_inclusions_to_effects()
            .map_err(|error| EditRefusal::Invalid(error.to_string()))
    }
}

#[cfg(all(test, feature = "files"))]
mod tests;
#[cfg(all(test, feature = "files"))]
mod tests_video;
