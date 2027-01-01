//! Copy to Materials: one new queued job per chosen material, each placed right after the one before it.
//!
//! A copy goes through the same loader, material resolver, template naming, output reservation and
//! insertion as every other new job. The dialog makes the copies of a run on one worker thread,
//! one after the other ([`copy_to_materials`]), and shows which one is made while Cancel stops
//! before the next. The material check set makes its copies in memory ([`copies_of`]) and adds
//! them with its stills.
//! The dialog's ticks and search text live in [`dialog`], the run in [`run`], not in Slint.

mod dialog;
mod run;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) use dialog::{Dialog, preview_rows};

use super::{
    material::{JobMaterials, MaterialChange, material_edit, resolve_job_material},
    naming::NameTemplates,
    save::{QueuedJob, deps, queue_new_job, stamped},
    video_curves::{Unmeasured, measure_copy_curves_while, placeholder_curves},
};
use crate::{
    JobCopyModel, MainWindow, RenderJobsModel,
    gui::{background::guarded, render_jobs::controller::unix_now, vault_desk::Vault},
};
use pleochroma::color::metrics::FIGURE_MODEL_VERSION;
use pleochroma_formats::native::design::{MAX_FILE_STEM_CHARS, portable_file_stem};
use pleochroma_render_jobs::{
    RenderJobFile,
    edit::{EditRefusal, JobEdit},
    job::JobKind,
    names::with_material_suffix,
    paths::path_text,
};
use slint::ComponentHandle as _;
use std::path::{Path, PathBuf};

/// What a panic of a copy is called in front of the cutter; its text is in the log.
const INTERNAL_ERROR: &str = "The copy could not be made because of an internal error.";

/// What the copies need of the window, taken on the window thread.
#[derive(Debug, Clone)]
pub(in crate::gui) struct CopyTools {
    /// The materials the copies can change to.
    pub(in crate::gui) materials: JobMaterials,
    /// The templates their names come from.
    pub(in crate::gui) names: NameTemplates,
}

impl CopyTools {
    /// The tools of the edit handles; `None` before `edit::setup` ran.
    pub(super) fn of_window() -> Option<Self> {
        deps().map(|deps| Self {
            materials: deps.materials(),
            names: NameTemplates::of(&deps.settings_store.snapshot().settings),
        })
    }
}

/// The copies of a run: the materials that were made with their job ids, and why it stopped
/// early.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::gui) struct Copies {
    /// Each material that has a copy, with the id of its job, in order.
    pub(in crate::gui) made: Vec<(String, i64)>,
    /// The sentence that stopped the run.
    pub(in crate::gui) refusal: Option<String>,
}

/// Registers `RenderJobsModel.open_copy_dialog` and every `JobCopyModel` callback.
pub(in crate::gui) fn setup(ui: &MainWindow) {
    let jobs = ui.global::<RenderJobsModel>();
    let weak = ui.as_weak();
    jobs.on_open_copy_dialog(move |id| {
        if let Some(ui) = weak.upgrade() {
            dialog::open_dialog(&ui, i64::from(id));
        }
    });

    let copy = ui.global::<JobCopyModel>();
    let weak = ui.as_weak();
    copy.on_toggle(move |name| {
        if let Some(ui) = weak.upgrade() {
            dialog::toggle(&ui, name.as_str());
        }
    });
    let weak = ui.as_weak();
    copy.on_query_changed(move |query| {
        if let Some(ui) = weak.upgrade() {
            dialog::set_query(&ui, query.as_str());
        }
    });
    let weak = ui.as_weak();
    copy.on_copy(move |materials| {
        if let Some(ui) = weak.upgrade() {
            let id = i64::from(ui.global::<JobCopyModel>().get_job_id());
            run::start_copy(&ui, id, dialog::to_strings(&materials));
        }
    });
    let weak = ui.as_weak();
    copy.on_cancel(move || {
        if let Some(ui) = weak.upgrade() {
            run::cancel(&ui);
        }
    });
}

/// The copies of picture `source` in each of `materials`, built in memory, in their order.
///
/// Each copy has a token of its own and the output of its source, which the caller replaces.
/// No library is locked and nothing is queued. It reads the edit handles of the window, so only
/// the window thread calls it.
///
/// # Errors
///
/// A sentence when Copy to Materials is not set up, a material is unknown or a copy breaks a
/// rule.
pub(in crate::gui::render_jobs) fn copies_of(
    source: &RenderJobFile,
    materials: &[String],
) -> Result<Vec<RenderJobFile>, String> {
    let choices = deps()
        .ok_or_else(|| "Copy to Materials is not set up.".to_string())?
        .materials();
    let known = choices.names();
    let now = unix_now();
    materials
        .iter()
        .map(|material| {
            let edit = plan_edit(&choices, source, material, &known)?;
            let copy = stamped(apply_edit(source, &edit)?, now)?;
            copy.validate().map_err(|error| error.to_string())?;
            Ok(copy)
        })
        .collect()
}

/// The worker checks Stop between copies and checks window ownership during the current copy.
pub(super) struct CopyControl<'a> {
    pub(super) next: &'a mut dyn FnMut(usize) -> bool,
    pub(super) current: &'a mut dyn FnMut() -> bool,
}

/// Copies job `source_id` to each of `materials`, one after the other, each behind the one
/// before. A tilt video measures its curves for each copy. It asks the disk and locks the
/// library, so only a worker calls it.
///
/// Stop leaves the copy in flight to finish. Losing the window stops a curve sweep at its next
/// gate and skips storing the unfinished copy. A refusal or panic ends the run with a sentence.
pub(super) fn copy_to_materials(
    vault: &Vault,
    tools: &CopyTools,
    source_id: i64,
    source: &RenderJobFile,
    materials: &[String],
    control: CopyControl<'_>,
) -> Copies {
    let known = tools.materials.names();
    let mut copies = Copies::default();
    let mut after = source_id;
    for material in materials {
        if !(control.next)(copies.made.len()) {
            break;
        }
        let answer = guarded("job-copies", || {
            copy_once(vault, tools, source, material, &known, after, control.current)
        });
        match made_or_why(answer) {
            Ok(Some(job)) => {
                after = job.id;
                copies.made.push((material.clone(), job.id));
            }
            Ok(None) => break,
            Err(message) => {
                copies.refusal = Some(message);
                break;
            }
        }
    }
    copies
}

/// Makes one copy of `source` in `material` behind job `after`, its curves measured when the
/// material changes them.
fn copy_once(
    vault: &Vault,
    tools: &CopyTools,
    source: &RenderJobFile,
    material: &str,
    known: &[String],
    after: i64,
    current: &mut dyn FnMut() -> bool,
) -> Result<Option<QueuedJob>, String> {
    let mut edit = plan_edit(&tools.materials, source, material, known)?;
    if edit.needs_curves(source) {
        let axes = video_axes(source);
        edit.curves = Some(placeholder_curves(axes.len()));
        edit.curves_model = FIGURE_MODEL_VERSION;
        let staged = apply_edit(source, &edit)?;
        #[cfg(feature = "ui-harness")]
        crate::harness_support::VIDEO_COPY_MEASURES.wait();
        match measure_copy_curves_while(&staged, &axes, &mut |_| current()) {
            Ok(curves) => edit.curves = Some(curves),
            Err(Unmeasured::Stopped) => return Ok(None),
            Err(Unmeasured::Failed(reason)) => return Err(reason),
        }
    }
    let mut job = apply_edit(source, &edit)?;
    job.output = path_text(&copy_output(&job, &tools.names.name_of(&job)))?;
    if !current() {
        return Ok(None);
    }
    queue_new_job(vault, after, &job).map(Some)
}

/// The one answer of a guarded copy: the job, the refusal, or the sentence for a panic.
fn made_or_why<T>(answer: Result<Result<T, String>, String>) -> Result<T, String> {
    answer.unwrap_or_else(|_| Err(INTERNAL_ERROR.to_owned()))
}

/// The edit that turns `source` into its copy in `material`: the resolved material and the new names.
pub(super) fn plan_edit(
    materials: &JobMaterials,
    source: &RenderJobFile,
    material: &str,
    known: &[String],
) -> Result<JobEdit, String> {
    let change = resolve_job_material(materials, source, material)?;
    Ok(copy_edit(source, change, material, known))
}

/// The material edit plus the label and, for a video, the video name of the copy.
fn copy_edit(
    source: &RenderJobFile,
    change: MaterialChange,
    material: &str,
    known: &[String],
) -> JobEdit {
    let (label, video_name) = copy_names(source, material, known);
    let mut edit = material_edit(change);
    edit.label = Some(label);
    edit.video_name = video_name;
    edit
}

/// The label of the copy and, for a tilt video, its video name: " · <material>" replaced or appended.
pub(super) fn copy_names(
    source: &RenderJobFile,
    material: &str,
    known: &[String],
) -> (String, Option<String>) {
    let label = with_material_suffix(&source.label, material, known);
    let video_name = match &source.kind {
        JobKind::TiltVideo(video) => {
            // A folder name is stored by the disk: every part is made portable, so that a
            // later copy finds the suffix of an earlier one and replaces it.
            let portable = |name: &str| portable_file_stem(name, MAX_FILE_STEM_CHARS);
            let known: Vec<String> = known.iter().map(|name| portable(name)).collect();
            let renamed =
                with_material_suffix(&portable(&video.video_name), &portable(material), &known);
            Some(portable(&renamed))
        }
        JobKind::Still(_) => None,
    };
    (label, video_name)
}

/// Applies `edit` to `source` and turns a refusal into a sentence.
fn apply_edit(source: &RenderJobFile, edit: &JobEdit) -> Result<RenderJobFile, String> {
    edit.apply(source).map_err(refusal_text)
}

/// The sentence for a refused edit.
fn refusal_text(refusal: EditRefusal) -> String {
    match refusal {
        EditRefusal::CurvesMissing => {
            "The tilt curves of the copy could not be measured.".to_string()
        }
        // The running sentence and a rule's sentence are the refusal's own.
        other @ (EditRefusal::Running | EditRefusal::Invalid(_)) => other.to_string(),
    }
}

/// The path a copy wants before it is reserved.
///
/// A picture goes beside the source with the template's file name. A video's frame folder is the
/// source's output folder plus the copy's own video name.
pub(super) fn copy_output(job: &RenderJobFile, template_name: &str) -> PathBuf {
    let folder = Path::new(&job.output)
        .parent()
        .map_or_default(Path::to_path_buf);
    match &job.kind {
        JobKind::Still(_) => folder.join(template_name),
        JobKind::TiltVideo(video) => folder.join(&video.video_name),
    }
}

/// The axes of a tilt video, in the order it shows them; empty for a picture.
fn video_axes(job: &RenderJobFile) -> Vec<u32> {
    match &job.kind {
        JobKind::TiltVideo(video) => video.axes_iter().collect(),
        JobKind::Still(_) => Vec::new(),
    }
}

/// `message`, then what the queue keeps: said whenever the run stops with a sentence.
fn partial(message: &str, made: usize, total: usize) -> String {
    format!("{message} {}", retained_note(made, total))
}

/// What the queue holds of a copy run that made `made` of `total` copies: said on every way out
/// of the dialog (finished, stopped with Cancel or the close button, or refused midway), so the
/// person never has to look in the queue to learn whether any copy exists.
fn retained_note(made: usize, total: usize) -> String {
    match made {
        0 => "No copy was made.".to_string(),
        1 if total <= 1 => "1 copy was added to the queue.".to_string(),
        _ if made >= total => format!("{made} copies were added to the queue."),
        _ => format!(
            "{made} of {total} copies were made and stay in the queue; the others were not made."
        ),
    }
}
