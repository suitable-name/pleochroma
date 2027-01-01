//! The callbacks of the edit dialog and of the rows' Edit and Duplicate, and the dialog's session.
//!
//! One edit is open at a time. Its seed (the job as loaded and the dialog's first values) lives in
//! a thread-local; every control move recomputes the footer, the notes and `can_save` from it.
//! No borrow of the session is held across a save, a picker or a measurement.

use crate::gui::messages::MessageKind;
use super::{
    curve_state::Measurement,
    footer::{EditKind, FooterFacts, Motion, VideoChanges, first_picture_field, footer_text},
    hdr_locate::{self, HDR_CHECKING_TEXT},
    load::load_from,
    material::{material_edit, resolve_job_material},
    naming::name_from_template,
    output::job_to_name,
    save::{EditDeps, deps, duplicate_on, install_deps, on_job_writer},
    save_gates::{Blocker, SaveAction, SaveFacts, SaveGates, long_run_note},
    seed::{
        Controls, SESSION, Seed, effective_axes, publish_notes, publish_static, read_controls,
        step_pending, write_controls,
    },
    video_curves::spawn_measure,
};
use crate::{
    JobEditModel, MainWindow, RenderJobsModel,
    bridge::render_thread::{RenderContext, ray_approximation_note},
    gui::{
        background::{Lost, Question, run_in_background, settled},
        pickers::{PickerKind, PickerRequest, pick},
        render_jobs::{
            controller::{is_running, job_changed},
            convert::job_state,
            tray_notice::{toast_kind, with_notice},
        },
        show_toast, vault_desk,
        window_local::window_local,
    },
    settings::SettingsPersister,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_net::scene::effects::SceneEffects;
use pleochroma_render_jobs::{
    JobKind, RenderJobFile,
    edit::{EditRefusal, JobEdit, Requeue, edit_rule},
    job::{MAX_FRAMES, MAX_TILT_AXES, OverlaySelection},
    tilt,
};
use pleochroma_vault::{
    db::sqlite::ExpectedRow,
    model::render_job::RenderJobMeta,
};
use saving::{Reading, do_save, read_settings};
use slint::{ComponentHandle as _, Weak};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicBool},
};

mod saving;

window_local! {
    /// The newest Edit or Load the Job Again.
    pub(super) static OPENING: Question, holds: |_| false;
}

/// One of the dialog's status switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusFlag {
    /// A curve measurement is running.
    Measuring,
    /// The save was refused.
    Refused,
    /// A press of Save Changes only confirms the long run.
    SaveNeedsConfirmation,
    /// A press of Save as New Job only confirms the long run.
    SaveAsNewNeedsConfirmation,
    /// The step is still being typed.
    StepUnfinished,
}

impl StatusFlag {
    /// This flag's bit in a [`StatusFlags`].
    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// The dialog's status switches as a bit set over [`StatusFlag`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct StatusFlags(u8);

impl StatusFlags {
    /// These flags, plus `flag` when `on`.
    #[must_use]
    const fn with(self, flag: StatusFlag, on: bool) -> Self {
        if on { Self(self.0 | flag.bit()) } else { self }
    }

    /// Whether `flag` is on.
    #[must_use]
    const fn has(self, flag: StatusFlag) -> bool {
        self.0 & flag.bit() != 0
    }
}

/// The dialog's status as one refresh computed it.
struct Status {
    footer: String,
    gates: SaveGates,
    flags: StatusFlags,
    message: String,
    /// The long-run sentence above the buttons; empty when the video is short or a still.
    long_run_note: String,
}

/// A curve measurement a refresh asks for: the job to measure, its axes, and what it is for.
struct MeasureRequest {
    basis: RenderJobFile,
    axes: Vec<u32>,
    ticket: Measurement,
    /// Raised when the dialog no longer waits for the sweep.
    stop: Arc<AtomicBool>,
}

/// Registers every `JobEditModel` callback and the rows' `edit_job` and `duplicate_job`.
pub(in crate::gui) fn setup(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    install_deps(EditDeps {
        render_ctx: Arc::clone(render_ctx),
        settings_store: Arc::clone(settings_store),
    });
    let model = ui.global::<JobEditModel>();
    model.on_edited(with_ui(ui, refresh));
    model.on_browse_folder(with_ui(ui, browse_folder));
    let weak = ui.as_weak();
    model.on_save(move |as_new| {
        if let Some(ui) = weak.upgrade() {
            do_save(&ui, as_new, Requeue::NotAsked);
        }
    });
    model.on_cancel(with_ui(ui, close));
    model.on_rename_from_template(with_ui(ui, rename_from_template));
    model.on_locate_hdr(with_ui(ui, hdr_locate::locate_hdr));
    let weak = ui.as_weak();
    model.on_material_chosen(move |name| {
        if let Some(ui) = weak.upgrade() {
            choose_material(&ui, name.as_str());
        }
    });
    model.on_load_again(with_ui(ui, load_again));
    let weak = ui.as_weak();
    model.on_requeue_answer(move |answer| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        match answer {
            1 => do_save(&ui, false, Requeue::SaveOnly),
            2 => do_save(&ui, false, Requeue::RenderAgain),
            _ => {}
        }
    });

    let rows = ui.global::<RenderJobsModel>();
    let weak = ui.as_weak();
    rows.on_edit_job(move |id| {
        if let Some(ui) = weak.upgrade() {
            open_dialog(&ui, i64::from(id), |_| ());
        }
    });
    let weak = ui.as_weak();
    rows.on_duplicate_job(move |id| {
        if let Some(ui) = weak.upgrade() {
            duplicate(&ui, i64::from(id));
        }
    });
}

/// A callback without arguments that runs `f` on the window.
fn with_ui(ui: &MainWindow, f: fn(&MainWindow)) -> impl Fn() + 'static {
    let weak: Weak<MainWindow> = ui.as_weak();
    move || {
        if let Some(ui) = weak.upgrade() {
            f(&ui);
        }
    }
}

// ---- Opening and closing ---------------------------------------------------------------

/// Asks for job `id` and opens the dialog on it when the answer lands. `on_refusal` runs when
/// the job cannot be edited.
fn open_dialog(ui: &MainWindow, id: i64, on_refusal: fn(&MainWindow)) {
    if id <= 0 {
        return;
    }
    let asked = OPENING.with(Question::ask);
    vault_desk::read(
        ui,
        asked,
        move |vault| vault.read(|db| load_from(db, id)),
        move |ui: &MainWindow, answer| land_opened(ui, id, answer, on_refusal),
    );
}

/// Opens the dialog on the loaded job; a refusal shows a toast.
pub(super) fn land_opened(
    ui: &MainWindow,
    id: i64,
    answer: Result<Result<(RenderJobMeta, RenderJobFile), String>, Lost>,
    on_refusal: fn(&MainWindow),
) {
    let Some(deps) = deps() else {
        return;
    };
    let (meta, job) = match settled(answer, "The job could not be opened") {
        Ok(loaded) => loaded,
        Err(sentence) => {
            show_toast(ui, &sentence, MessageKind::Error);
            on_refusal(ui);
            return;
        }
    };
    let state = job_state(meta.state);
    let refusal = match edit_rule(state) {
        Err(refusal) => Some(refusal.to_string()),
        Ok(_) => is_running(id).then(|| EditRefusal::Running.to_string()),
    };
    if let Some(refusal) = refusal {
        show_toast(ui, &refusal, MessageKind::Info);
        on_refusal(ui);
        return;
    }
    let mut materials = deps.materials().names();
    if !materials.contains(&job.scene.material.name) {
        materials.insert(0, job.scene.material.name.clone());
    }
    let expected = ExpectedRow::from_meta(&meta);
    let seed = Seed::new(id, expected, state, job, materials);
    forget_session();
    ui.global::<JobEditModel>().set_requeue_question_open(false);
    write_controls(ui, &seed.controls);
    publish_static(ui, &seed);
    let map = seed
        .job
        .hdr_path(Path::new(&seed.job.output).parent().unwrap_or_else(|| Path::new("")));
    let generation = seed.generation;
    SESSION.set(Some(seed));
    refresh(ui);
    ui.global::<JobEditModel>().set_open(true);
    if let Some(path) = map {
        look_for_hdr_file(ui, generation, path);
    }
}

/// Looks once, on a thread, whether the job's HDR map is there.
fn look_for_hdr_file(ui: &MainWindow, generation: u64, path: PathBuf) {
    run_in_background(
        "job-hdr-file",
        ui,
        move || path.exists(),
        move |ui: &MainWindow, answer| {
            let landed = SESSION.with_mut(|cell| {
                cell.as_mut()
                    .filter(|seed| seed.generation == generation)
                    .map(|seed| seed.note_hdr_file(answer))
                    .is_some()
            });
            if landed {
                refresh(ui);
            }
        },
    );
}

/// Closes the dialog and forgets the session; an answer that is still on its way does not open
/// it again.
pub(super) fn close(ui: &MainWindow) {
    OPENING.with(Question::withdraw);
    forget_session();
    let model = ui.global::<JobEditModel>();
    model.set_requeue_question_open(false);
    model.set_step_held(false);
    model.set_open(false);
}

pub(super) fn forget_session() {
    drop(SESSION.take());
}

/// "Load the Job Again": drops the edits and seeds the dialog from the row again.
fn load_again(ui: &MainWindow) {
    let id = SESSION.with(|cell| cell.as_ref().map(|seed| seed.id));
    let Some(id) = id else {
        return;
    };
    open_dialog(ui, id, close);
}

/// Duplicate: a queued copy of job `id` right after it, with its own output.
fn duplicate(ui: &MainWindow, id: i64) {
    if id <= 0 {
        return;
    }
    on_job_writer(
        ui,
        move |vault| duplicate_on(vault, id),
        move |ui: &MainWindow, answer| match settled(answer, "The job could not be duplicated") {
            Ok((queued, notice)) => {
                job_changed(queued.id);
                let message = format!("Job {id} duplicated as job {}.", queued.id);
                let kind = toast_kind(MessageKind::Success, notice.is_some());
                show_toast(ui, &with_notice(message, notice.as_deref()), kind);
            }
            Err(sentence) => show_toast(ui, &sentence, MessageKind::Error),
        },
    );
}

// ---- Keeping the dialog in step with the controls ----------------------------------------

/// Resolves the material the combo now shows, once per change.
fn sync_material(seed: &mut Seed, now: &Controls) {
    if now.material_index == seed.material_index {
        return;
    }
    seed.material_index = now.material_index;
    seed.material_blocked = false;
    seed.material_edit = None;
    seed.material_note.clear();
    seed.message.clear();
    if now.material_index == seed.controls.material_index {
        return;
    }
    let Some(name) = usize::try_from(now.material_index)
        .ok()
        .and_then(|at| seed.materials.get(at))
        .cloned()
    else {
        block_material(seed, "Choose an available material.".to_string());
        return;
    };
    let Some(deps) = deps() else {
        block_material(seed, "The material list is not ready.".to_string());
        return;
    };
    let resolved = resolve_job_material(&deps.materials(), &seed.job, &name);
    match resolved {
        Ok(change) => {
            seed.material_note = if seed.job.engine.is_ray() {
                ray_material_note(&change.material, &seed.job.scene.effects)
            } else {
                "Haze, crystal axes, inclusions and color zones are reset to the new material."
                    .to_string()
            };
            seed.material_edit = Some(material_edit(change));
        }
        Err(sentence) => block_material(seed, sentence),
    }
}

fn block_material(seed: &mut Seed, sentence: String) {
    seed.material_note.clone_from(&sentence);
    seed.message = sentence;
    seed.material_blocked = true;
}

/// The note under the material combo of a Ray-Traced job: what that engine leaves out of the new
/// material with the job's effects, or that the effects stay as they are.
fn ray_material_note(material: &GemMaterial, effects: &SceneEffects) -> String {
    ray_approximation_note(material, effects)
        .unwrap_or_else(|| "The job's effects stay as they are.".to_owned())
}

/// The frames the video has after the edit; 1 for a still.
fn frames_after(seed: &Seed, now: &Controls, edit: &JobEdit) -> u32 {
    let JobKind::TiltVideo(video) = &seed.job.kind else {
        return 1;
    };
    if edit.sweep.is_none() && edit.axes.is_none() {
        return video.total_frames;
    }
    let (start, end, step) = edit
        .sweep
        .unwrap_or((video.start_deg, video.end_deg, video.step_deg));
    // A sweep with more frames per axis than a job may hold is shown as the most, not counted.
    if !u32::try_from(tilt::frame_count(start, end, step)).is_ok_and(|frames| frames <= MAX_FRAMES)
    {
        return u32::MAX;
    }
    let axes = effective_axes(seed, now);
    u32::try_from(tilt::pose_count(&axes, start, end, step)).unwrap_or(u32::MAX)
}

/// The curve measurement this edit needs, if it has not been made or asked for yet.
fn measurement_for(seed: &mut Seed, edit: &JobEdit) -> Result<Option<MeasureRequest>, String> {
    if seed.curves.is_running() {
        return Ok(None);
    }
    if let Some(message) = seed.curves.failed() {
        return Err(message.to_owned());
    }
    // Only the material decides the curves; every axis is measured, so ticking one later
    // needs no new sweep.
    let basis_edit = JobEdit {
        material: edit.material.clone(),
        effects_material_inclusions: edit.effects_material_inclusions.clone(),
        fluorescence: edit.fluorescence.clone(),
        overlay: Some(OverlaySelection::default()),
        ..JobEdit::default()
    };
    let basis = basis_edit
        .apply(&seed.job)
        .map_err(|refusal| refusal.to_string())?;
    let (ticket, stop) = seed.curves.begin(seed.generation);
    Ok(Some(MeasureRequest {
        basis,
        axes: (0_u32..).take(MAX_TILT_AXES).collect(),
        ticket,
        stop,
    }))
}

/// The status switches of the dialog as `facts` and the other findings give them.
fn status_flags(facts: &SaveFacts, measuring: bool, refused: bool, pending: bool) -> StatusFlags {
    StatusFlags::default()
        .with(StatusFlag::Measuring, measuring)
        .with(StatusFlag::Refused, refused)
        .with(StatusFlag::StepUnfinished, pending)
        .with(
            StatusFlag::SaveNeedsConfirmation,
            facts.needs_confirmation(SaveAction::Save),
        )
        .with(
            StatusFlag::SaveAsNewNeedsConfirmation,
            facts.needs_confirmation(SaveAction::SaveAsNew),
        )
}

/// The sentence under the buttons: a changed row, else why nothing can be saved, else that a
/// map is being checked, else what the last action said.
pub(super) fn shown_message(seed: &Seed, refusal: Option<&str>) -> String {
    seed.refused
        .clone()
        .or_else(|| refusal.map(str::to_owned))
        .unwrap_or_else(|| {
            if seed.hdr_checking {
                HDR_CHECKING_TEXT.to_owned()
            } else {
                seed.message.clone()
            }
        })
}

/// Works out the footer, the notes' inputs and `can_save` for the dialog as it stands.
fn analyse(
    seed: &mut Seed,
    now: &Controls,
    held: bool,
) -> (Status, Option<MeasureRequest>, u32) {
    let mut reading = read_settings(seed, now);
    let mut request = None;
    if reading.facts.blocker == Some(Blocker::Measuring) {
        match measurement_for(seed, &reading.edit) {
            Ok(asked) => request = asked,
            Err(sentence) => {
                // A measurement that cannot start is a refusal, not one that is awaited.
                reading.facts.blocker = Some(Blocker::Refused);
                reading.refusal = Some(sentence);
            }
        }
    }
    let Reading {
        edit,
        refusal,
        mut facts,
    } = reading;
    let measuring = facts.blocker == Some(Blocker::Measuring);
    let total_frames = frames_after(seed, now, &edit);
    let footer_facts = FooterFacts {
        state: seed.state,
        is_video: seed.is_video(),
        frames_done: seed.expected.frames_done,
        edit: EditKind {
            edited: facts.edited,
            only_label: edit.only_label_or_name(),
            resets: edit.resets_progress(&seed.job),
        },
        field: first_picture_field(
            &seed.controls,
            now,
            seed.material_edit.is_some(),
            seed.is_video(),
        ),
        video: VideoChanges {
            samples_moved: now.sample_exponent != seed.controls.sample_exponent
                || now.picked.samples != seed.controls.picked.samples,
            motion: Motion::of(edit.sweep.is_some(), edit.axes.is_some()),
            folder_changed: seed.is_video() && (edit.output.is_some() || edit.video_name.is_some()),
        },
        measuring,
        total_frames,
    };
    let pending = step_pending(now, held, refusal.as_deref());
    let message = shown_message(seed, refusal.as_deref().filter(|_| !pending));
    // A long-run confirmation belongs to the settings it was given for: anything else drops
    // it, so changing a setting and changing it back asks for the second press again.
    facts.armed = facts.settled();
    seed.armed_long_run.clone_from(&facts.armed);
    let flags = status_flags(&facts, measuring, seed.refused.is_some(), pending);
    let status = Status {
        footer: footer_text(&footer_facts),
        gates: facts.gates(),
        flags,
        message,
        long_run_note: long_run_note(&facts),
    };
    (status, request, total_frames)
}

/// Recomputes everything the dialog shows from its controls.
pub(super) fn refresh(ui: &MainWindow) {
    let availability = crate::gui::remote::current_availability(ui);
    let now = read_controls(ui);
    let held = ui.global::<JobEditModel>().get_step_held();
    let analysed = SESSION.with_mut(|slot| {
        let seed = slot.as_mut()?;
        let (status, request, total_frames) = analyse(seed, &now, held);
        publish_notes(ui, seed, &now, availability, total_frames);
        Some((status, request))
    });
    let Some((status, request)) = analysed else {
        return;
    };
    let model = ui.global::<JobEditModel>();
    model.set_footer_text(status.footer.as_str().into());
    model.set_can_save(status.gates.save);
    model.set_can_save_as_new(status.gates.save_as_new);
    model.set_measuring_curves(status.flags.has(StatusFlag::Measuring));
    model.set_message(status.message.as_str().into());
    model.set_refused(status.flags.has(StatusFlag::Refused));
    model.set_step_unfinished(status.flags.has(StatusFlag::StepUnfinished));
    model.set_long_run_note(status.long_run_note.as_str().into());
    model.set_save_needs_confirmation(status.flags.has(StatusFlag::SaveNeedsConfirmation));
    model.set_save_as_new_needs_confirmation(
        status.flags.has(StatusFlag::SaveAsNewNeedsConfirmation),
    );
    if let Some(request) = request {
        let MeasureRequest {
            basis,
            axes,
            ticket,
            stop,
        } = request;
        spawn_measure(ui, basis, axes, stop, move |ui, result| {
            on_measured(ui, ticket, result);
        });
    }
}

/// A curve measurement ended: keeps its result when the dialog still wants it.
fn on_measured(
    ui: &MainWindow,
    ticket: Measurement,
    result: Result<Vec<pleochroma_render_jobs::job::MetricCurvesData>, String>,
) {
    let now = read_controls(ui);
    let current = SESSION.with_mut(|slot| {
        slot.as_mut().is_some_and(|seed| {
            seed.curves.follow(now.material_index);
            seed.curves.accept(ticket, result)
        })
    });
    if current {
        refresh(ui);
    }
}

/// The material combo picked `name`.
fn choose_material(ui: &MainWindow, name: &str) {
    let index = SESSION.with(|cell| {
        cell.as_ref().and_then(|seed| {
            seed.materials
                .iter()
                .position(|candidate| candidate == name)
                .and_then(|at| i32::try_from(at).ok())
        })
    });
    if let Some(index) = index {
        ui.global::<JobEditModel>().set_material_index(index);
    }
    refresh(ui);
}

// ---- Pickers and the template ------------------------------------------------------------

/// The output folder picker.
fn browse_folder(ui: &MainWindow) {
    let generation = SESSION.with(|cell| cell.as_ref().map(|seed| seed.generation));
    let Some(generation) = generation else {
        return;
    };
    let start = ui.global::<JobEditModel>().get_output_folder().to_string();
    let request = PickerRequest {
        kind: PickerKind::PickFolder,
        title: Some("Output Folder".to_string()),
        filters: Vec::new(),
        default_file_name: None,
        start_at: (!start.is_empty()).then(|| PathBuf::from(start)),
    };
    pick(ui, request, move |ui, picked| {
        let current = SESSION.with(|cell| {
            cell
                .as_ref()
                .is_some_and(|seed| seed.generation == generation)
        });
        if current && let Some(folder) = picked {
            let text = folder.to_string_lossy().into_owned();
            ui.global::<JobEditModel>()
                .set_output_folder(text.as_str().into());
            refresh(ui);
        }
    });
}

/// Rename from Template: the file name (or video name) from the current template.
fn rename_from_template(ui: &MainWindow) {
    let now = read_controls(ui);
    let named = SESSION.with_mut(|slot| {
        slot.as_mut().map(|seed| {
            sync_material(seed, &now);
            (job_to_name(seed, &now), seed.is_video())
        })
    });
    let Some((job, is_video)) = named else {
        return;
    };
    match job.and_then(|job| name_from_template(&job)) {
        Ok(name) => {
            let model = ui.global::<JobEditModel>();
            if is_video {
                model.set_video_name(name.as_str().into());
            } else {
                model.set_file_name(name.as_str().into());
            }
            refresh(ui);
        }
        Err(sentence) => ui
            .global::<JobEditModel>()
            .set_message(sentence.as_str().into()),
    }
}

#[cfg(test)]
mod tests;
