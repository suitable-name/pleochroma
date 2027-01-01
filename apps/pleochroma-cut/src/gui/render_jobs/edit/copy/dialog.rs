//! The Copy to Materials dialog: its state, the checklist, the ticks and the preview rows.

use super::{
    super::{
        load::load_from,
        naming::{JobKindTag, queued_outputs, reserve_in},
        video_curves::placeholder_curves,
    },
    CopyTools, apply_edit, copy_output, plan_edit, video_axes,
};
use crate::{
    JobCopyChoice, JobCopyModel, JobCopyPreview, MainWindow,
    gui::{
        background::{Asked, Lost, Question, run_in_background, settled},
        model_sync::{push_rows, sync_rows},
        vault_desk,
        window_local::window_local,
    },
};
use pleochroma::color::metrics::FIGURE_MODEL_VERSION;
use pleochroma_render_jobs::{RenderJobFile, job::JobKind};
use pleochroma_vault::model::render_job::RenderJobMeta;
use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString, VecModel};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// What the dialog says is reset in each copy.
const RESET_NOTE: &str = "Haze, crystal axes and the material's own inclusions and color zones are reset to each new material; girdle width, edge rounding, lighting, camera and output folder are kept.";

/// The sentence added for a tilt video.
const VIDEO_NOTE: &str = " The tilt curves are measured again for each copy, one after the other.";

window_local! {
    /// The open dialog's state.
    pub(super) static DIALOG: Option<Dialog>, holds: |_| false;
}

window_local! {
    /// The newest Copy to Materials.
    static OPENING: Question, holds: |_| false;
}

/// What the open dialog knows: its source job, the choices and the ticks.
#[derive(Debug, Clone)]
pub(in crate::gui::render_jobs::edit) struct Dialog {
    source: Arc<RenderJobFile>,
    names: Vec<String>,
    ticked: Vec<String>,
    pub(in crate::gui::render_jobs::edit) query: String,
    /// What the last run said; it stands before the preview's sentence.
    pub(in crate::gui::render_jobs::edit) note: String,
    /// What the preview of the new names said.
    pub(in crate::gui::render_jobs::edit) refusal: String,
    /// What the preview is built with; `None` outside a window that was set up.
    pub(in crate::gui::render_jobs::edit) tools: Option<CopyTools>,
    /// The preview that is wanted.
    pub(super) question: Question,
}

impl Dialog {
    /// A dialog for `source` over the checklist `names`, with `ticked` already ticked.
    pub(in crate::gui::render_jobs::edit) fn new(
        source: impl Into<Arc<RenderJobFile>>,
        names: Vec<String>,
        ticked: Vec<String>,
    ) -> Self {
        Self {
            source: source.into(),
            names,
            ticked,
            query: String::new(),
            note: String::new(),
            refusal: String::new(),
            tools: None,
            question: Question::default(),
        }
    }

    /// The sentence the dialog shows: the run's, else the preview's.
    pub(in crate::gui::render_jobs::edit) fn message(&self) -> &str {
        if self.note.is_empty() {
            &self.refusal
        } else {
            &self.note
        }
    }

    /// Flips the tick of `name`; the source's own material and an unknown name cannot be
    /// ticked. Returns whether a tick changed, which also drops the last run's sentence.
    pub(in crate::gui::render_jobs::edit) fn toggle(&mut self, name: &str) -> bool {
        if name == self.source_material() || !self.names.iter().any(|known| known == name) {
            return false;
        }
        if let Some(index) = self.ticked.iter().position(|ticked| ticked == name) {
            self.ticked.remove(index);
        } else {
            self.ticked.push(name.to_string());
        }
        self.note.clear();
        true
    }

    /// Takes the ticks off `names`: their copies are made.
    pub(in crate::gui::render_jobs::edit) fn untick(&mut self, names: &[String]) {
        self.ticked.retain(|ticked| !names.contains(ticked));
    }

    /// What the preview needs next, after the ticks changed.
    fn next_preview(&mut self) -> NextPreview {
        let picked = self.picked();
        if picked.is_empty() {
            self.question.withdraw();
            return NextPreview::Show(None);
        }
        let Some(tools) = self.tools.clone() else {
            self.question.withdraw();
            return NextPreview::Show(Some("Copy to Materials is not set up.".to_string()));
        };
        NextPreview::Build(Box::new(CopyRowsJob {
            asked: self.question.ask(),
            tools,
            source: Arc::clone(&self.source),
            picked,
        }))
    }

    /// The material of the source job, which cannot be ticked.
    pub(in crate::gui::render_jobs::edit) fn source_material(&self) -> &str {
        &self.source.scene.material.name
    }

    /// The ticked materials in checklist order.
    pub(in crate::gui::render_jobs::edit) fn picked(&self) -> Vec<String> {
        self.names
            .iter()
            .filter(|name| self.ticked.contains(name))
            .cloned()
            .collect()
    }

    /// The checklist rows: the names that contain the trimmed search text in any case, each with
    /// its tick.
    pub(in crate::gui::render_jobs::edit) fn choices(&self) -> Vec<JobCopyChoice> {
        let needle = self.query.trim().to_lowercase();
        self.names
            .iter()
            .filter(|name| needle.is_empty() || name.to_lowercase().contains(&needle))
            .map(|name| JobCopyChoice {
                name: name.as_str().into(),
                ticked: self.ticked.contains(name),
            })
            .collect()
    }
}

/// What follows a change of the ticks.
enum NextPreview {
    /// No rows, and this sentence.
    Show(Option<String>),
    /// The rows are worked out on a thread.
    Build(Box<CopyRowsJob>),
}

/// What the thread of one preview works with.
struct CopyRowsJob {
    asked: Asked,
    tools: CopyTools,
    source: Arc<RenderJobFile>,
    picked: Vec<String>,
}

/// The new jobs as the dialog lists them.
#[derive(Debug, Default)]
pub(in crate::gui::render_jobs::edit) struct Preview {
    /// One row for each material that can be copied.
    pub(in crate::gui::render_jobs::edit) rows: Vec<JobCopyPreview>,
    /// The sentence of the first material that cannot be copied.
    pub(in crate::gui::render_jobs::edit) refusal: Option<String>,
}

/// The strings of a Slint list.
pub(super) fn to_strings(list: &ModelRc<SharedString>) -> Vec<String> {
    list.iter().map(|item| item.to_string()).collect()
}

/// A Slint list of `values`.
fn string_model(values: &[String]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        values
            .iter()
            .map(|value| SharedString::from(value.as_str()))
            .collect::<Vec<_>>(),
    ))
}

/// Asks for job `id` and opens the dialog on it when the answer lands.
pub(super) fn open_dialog(ui: &MainWindow, id: i64) {
    if id <= 0 || ui.global::<JobCopyModel>().get_busy() {
        return;
    }
    let asked = OPENING.with(Question::ask);
    vault_desk::read(
        ui,
        asked,
        move |vault| vault.read(|db| load_from(db, id)),
        move |ui: &MainWindow, answer| land_opened(ui, id, answer),
    );
}

/// Fills the dialog with the loaded job, or with why it cannot be opened.
fn land_opened(
    ui: &MainWindow,
    id: i64,
    answer: Result<Result<(RenderJobMeta, RenderJobFile), String>, Lost>,
) {
    let model = ui.global::<JobCopyModel>();
    if model.get_busy() {
        return;
    }
    let loaded = settled(answer, "The job could not be opened").and_then(|(meta, job)| {
        let tools = CopyTools::of_window()
            .ok_or_else(|| "Copy to Materials is not set up.".to_string())?;
        Ok((meta, job, tools))
    });
    forget_dialog();
    model.set_message(SharedString::new());
    model.set_busy(false);
    model.set_busy_text(SharedString::new());
    model.set_query(SharedString::new());
    model.set_job_id(i32::try_from(id).unwrap_or(-1));
    match loaded {
        Ok((meta, job, tools)) => {
            let names = tools.materials.names();
            let is_video = matches!(job.kind, JobKind::TiltVideo(_));
            model.set_source_label(meta.label.as_str().into());
            model.set_source_summary(meta.summary.as_str().into());
            model.set_source_material(job.scene.material.name.as_str().into());
            model.set_reset_note(
                if is_video {
                    format!("{RESET_NOTE}{VIDEO_NOTE}")
                } else {
                    RESET_NOTE.to_string()
                }
                .into(),
            );
            model.set_materials(string_model(&names));
            let mut dialog = Dialog::new(job, names, Vec::new());
            dialog.tools = Some(tools);
            DIALOG.set(Some(dialog));
            publish_choices(ui);
            ask_preview(ui);
        }
        Err(message) => {
            model.set_source_label(SharedString::new());
            model.set_source_summary(SharedString::new());
            model.set_source_material(SharedString::new());
            model.set_materials(string_model(&[]));
            sync_rows(
                &model.get_choices(),
                Vec::new(),
                |row: &JobCopyChoice| row.name.clone(),
                |new| model.set_choices(new),
            );
            model.set_picked(string_model(&[]));
            model.set_preview(ModelRc::new(VecModel::from(Vec::<JobCopyPreview>::new())));
            model.set_message(message.into());
        }
    }
    model.set_open(true);
}

/// Closes the dialog and forgets its state.
pub(super) fn close_dialog(ui: &MainWindow) {
    OPENING.with(Question::withdraw);
    ui.global::<JobCopyModel>().set_open(false);
    forget_dialog();
}

/// Drops the dialog's state; a preview that is still being worked out is not wanted.
fn forget_dialog() {
    if let Some(old) = DIALOG.take() {
        old.question.withdraw();
    }
}

/// The source job of the open dialog.
pub(super) fn source() -> Option<Arc<RenderJobFile>> {
    DIALOG.with(|slot| slot.as_ref().map(|state| Arc::clone(&state.source)))
}

/// Drops the sentence of the last run.
pub(super) fn forget_note() {
    DIALOG.with_mut(|slot| {
        if let Some(state) = slot.as_mut() {
            state.note.clear();
        }
    });
}

/// A run ended, or did not start: unticks the materials `made`, and shows `message` in the
/// dialog until the ticks change.
pub(super) fn copies_made(ui: &MainWindow, made: &[String], message: String) {
    let open = DIALOG.with_mut(|slot| {
        slot.as_mut().is_some_and(|state| {
            state.untick(made);
            state.note.clone_from(&message);
            true
        })
    });
    if open {
        publish_choices(ui);
        ask_preview(ui);
    } else {
        ui.global::<JobCopyModel>().set_message(message.into());
    }
}

/// Writes the checklist, the ticked list and the dialog's sentence into the model.
pub(super) fn publish_choices(ui: &MainWindow) {
    let state = DIALOG.with(|slot| {
        slot.as_ref().map(|state| {
            (
                state.choices(),
                state.picked(),
                state.message().to_string(),
            )
        })
    });
    let Some((rows, picked, message)) = state else {
        return;
    };
    let picked: Vec<SharedString> = picked.iter().map(|name| name.as_str().into()).collect();

    let model = ui.global::<JobCopyModel>();
    sync_rows(
        &model.get_choices(),
        rows,
        |row| row.name.clone(),
        |new| model.set_choices(new),
    );
    push_rows(&model.get_picked(), picked, |new| model.set_picked(new));
    model.set_message(message.into());
}

/// Writes `preview` into the model of the open dialog.
fn land_preview(ui: &MainWindow, preview: Preview) {
    let Preview { rows, refusal } = preview;
    let message = DIALOG.with_mut(|slot| {
        slot.as_mut().map(|state| {
            state.refusal = refusal.unwrap_or_default();
            state.message().to_string()
        })
    });
    let Some(message) = message else {
        return;
    };
    let model = ui.global::<JobCopyModel>();
    push_rows(&model.get_preview(), rows, |new| model.set_preview(new));
    model.set_message(message.into());
}

/// Shows the new jobs of the ticked materials, worked out on a thread; without a tick the
/// list is empty at once.
fn ask_preview(ui: &MainWindow) {
    let next = DIALOG.with_mut(|slot| slot.as_mut().map(Dialog::next_preview));
    match next {
        None => {}
        Some(NextPreview::Show(refusal)) => land_preview(
            ui,
            Preview {
                rows: Vec::new(),
                refusal,
            },
        ),
        Some(NextPreview::Build(job)) => build_preview(ui, *job),
    }
}

/// Works the preview out on its own thread: one read of the queue, then the disk.
fn build_preview(ui: &MainWindow, job: CopyRowsJob) {
    let CopyRowsJob {
        asked,
        tools,
        source,
        picked,
    } = job;
    let vault = vault_desk::vault();
    let wanted = asked.clone();
    run_in_background(
        "job-copy-preview",
        ui,
        move || {
            let taken = vault
                .ok_or_else(|| "The job list is not available.".to_string())
                .and_then(|vault| vault.read(|db| queued_outputs(db, None)));
            match taken {
                Ok(taken) => preview_rows(
                    &tools,
                    &source,
                    &picked,
                    taken,
                    &|path| path.exists(),
                    &|| wanted.still_wanted(),
                ),
                Err(sentence) => Some(Preview {
                    rows: Vec::new(),
                    refusal: Some(sentence),
                }),
            }
        },
        move |ui: &MainWindow, answer| {
            if !asked.still_wanted() {
                return;
            }
            match answer {
                Ok(Some(preview)) => land_preview(ui, preview),
                Ok(None) => {}
                Err(lost) => land_preview(
                    ui,
                    Preview {
                        rows: Vec::new(),
                        refusal: Some(lost.sentence("The new names could not be worked out")),
                    },
                ),
            }
        },
    );
}

/// The rows of the `picked` materials, their names free against `taken`, the disk and each
/// other. `None` when the answer is no longer wanted. The first material that cannot be copied
/// is the refusal; the others are listed.
pub(in crate::gui::render_jobs::edit) fn preview_rows(
    tools: &CopyTools,
    source: &RenderJobFile,
    picked: &[String],
    mut taken: Vec<PathBuf>,
    exists: &dyn Fn(&Path) -> bool,
    wanted: &dyn Fn() -> bool,
) -> Option<Preview> {
    let known = tools.materials.names();
    let mut preview = Preview::default();
    for material in picked {
        if !wanted() {
            return None;
        }
        match preview_one(tools, source, material, &known, &taken, exists) {
            Ok((row, path)) => {
                taken.push(path);
                preview.rows.push(row);
            }
            Err(message) => {
                preview.refusal.get_or_insert(message);
            }
        }
    }
    Some(preview)
}

/// One preview row and the path it would write.
fn preview_one(
    tools: &CopyTools,
    source: &RenderJobFile,
    material: &str,
    known: &[String],
    taken: &[PathBuf],
    exists: &dyn Fn(&Path) -> bool,
) -> Result<(JobCopyPreview, PathBuf), String> {
    let mut edit = plan_edit(&tools.materials, source, material, known)?;
    if edit.needs_curves(source) {
        edit.curves = Some(placeholder_curves(video_axes(source).len()));
        edit.curves_model = FIGURE_MODEL_VERSION;
    }
    let staged = apply_edit(source, &edit)?;
    let wanted = copy_output(&staged, &tools.names.name_of(&staged));
    let path = reserve_in(&wanted, JobKindTag::of(&staged), taken, exists);
    let file_name = path
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    let row = JobCopyPreview {
        label: staged.label.as_str().into(),
        file_name: file_name.into(),
    };
    Ok((row, path))
}

/// Whether the copies of the ticked materials are being made: the ticked set is then the run's
/// own and a click may not change it.
fn copies_running(ui: &MainWindow) -> bool {
    ui.global::<JobCopyModel>().get_busy()
}

/// Flips the tick of `name`; the source's own material cannot be ticked.
pub(super) fn toggle(ui: &MainWindow, name: &str) {
    if copies_running(ui) {
        return;
    }
    let changed =
        DIALOG.with_mut(|slot| slot.as_mut().is_some_and(|state| state.toggle(name)));
    if changed {
        publish_choices(ui);
        ask_preview(ui);
    }
}

/// Stores the search text and shows the matching rows.
pub(super) fn set_query(ui: &MainWindow, query: &str) {
    let changed = DIALOG.with_mut(|slot| {
        let state = slot.as_mut()?;
        state.query = query.to_string();
        Some(())
    });
    if changed.is_some() {
        publish_choices(ui);
    }
}
