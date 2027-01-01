//! What the buttons of the Variants view do: save, rename, change a note, delete and open.
//!
//! Comparing two designs is in [`super::comparing`].
//!
//! Every function runs on the UI thread. The ones that need the library go to a worker (the
//! vault desk, or a thread of their own when they also draw a picture) and finish in a
//! continuation that gets the window's shared state from the job's answer, if that window
//! still exists. `VariantsModel.busy` is on from the click until the continuation runs. No
//! `EditorState` borrow is held across a call into Slint, except the refresh that follows an
//! edit of the open design (see `put_in_place`).

use super::{
    Deps, Origin, adopt_open_design, capture, identity_of, jobs::landing,
    material::open_into, publish, refresh, store, unix_now,
};
use crate::{
    GuideModel, MainWindow, PhysicscolorModel, VariantsModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::{Asked, Lost, run_in_background},
        editor::{
            callbacks::{HistoryMove, refresh_after_renumbering_move},
            native_io::{RestoredMaterial, install_restored},
            state::EditorState,
        },
        messages::MessageKind,
        optics::physics_state::PHYSICS_COLOR_UI,
        show_toast,
        tutorial_events::raise,
        vault_desk,
    },
};
use pleochroma_cut_core::{Design, native::CustomMaterialSnapshot};
use pleochroma_editor::{
    commands::rules::NEEDS_ADVANCED,
    guide::{HistoryView, solving_events::VARIANT_SAVED},
    notes::with_notes,
    variants::{
        capture::{Captured, StepInfo, capture_for_save, step_info},
        form::{self, Form, FormView},
        landing::{Landing, Step, Tone, after_edit, after_save},
        origin::{OpenDesign, delete_forgets_branch},
        rows::{self, SavedVariant},
        texts::{
            DELETED_TEXT, EDITOR_BUSY_TEXT, NO_DESIGN_TEXT, NOTE_CLEARED_TEXT, NOTE_SAVED_TEXT,
            RENAMED_TEXT, VARIANT_GONE_TEXT, WAIT_TEXT, already_same_text, opened_text,
        },
    },
};
use pleochroma_vault::model::design_variant::VariantSummary;
use slint::{ComponentHandle, SharedString};
use std::rc::Rc;

// --- small helpers -------------------------------------------------------------------------

/// Whether a save, rename, delete, open or comparison is still being worked out; says so if it
/// is.
pub(super) fn is_busy(ui: &MainWindow, deps: &Deps) -> bool {
    let busy = deps.page.borrow().busy;
    if busy {
        show_toast(ui, WAIT_TEXT, MessageKind::Info);
    }
    busy
}

/// Why no form may open, if none may: something is being worked out, or the Variants view cannot
/// show it.
pub(super) fn form_refusal(busy: bool, advanced: bool) -> Option<String> {
    if busy {
        Some(WAIT_TEXT.to_owned())
    } else if advanced {
        None
    } else {
        Some(format!("{NEEDS_ADVANCED}."))
    }
}

/// Whether a form may open now: nothing is being worked out, and the Variants view can show it.
fn form_may_open(ui: &MainWindow, deps: &Rc<Deps>) -> bool {
    let busy = deps.page.borrow().busy;
    let advanced = ui.global::<GuideModel>().invoke_shows_advanced();
    form_refusal(busy, advanced).is_none_or(|reason| {
        show_toast(ui, &reason, MessageKind::Info);
        false
    })
}

pub(super) fn set_busy(ui: &MainWindow, deps: &Deps, busy: bool) {
    deps.page.borrow_mut().busy = busy;
    ui.global::<VariantsModel>().set_busy(busy);
}

/// Marks the page busy for a job about to start and returns where it starts from, which the
/// job's answer must bring back ([`Origin::standing`]); says so and returns `None` while the
/// editor state is in use.
fn start_operation(ui: &MainWindow, deps: &Deps) -> Option<Origin> {
    let Some(origin) = deps.origin() else {
        show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
        return None;
    };
    set_busy(ui, deps, true);
    Some(origin)
}

/// The kind of message a tone is shown as.
const fn kind_of(tone: Tone) -> MessageKind {
    match tone {
        Tone::Success => MessageKind::Success,
        Tone::Info => MessageKind::Info,
        Tone::Error => MessageKind::Error,
    }
}

/// Does to the page what `landing` says, for an action that started at `origin`.
pub(super) fn carry_out(ui: &MainWindow, deps: &Rc<Deps>, origin: &Origin, landing: Landing) {
    let form_open = deps.page.borrow().form != Form::Closed;
    for step in landing.steps(form_open) {
        match step {
            Step::Unlock => set_busy(ui, deps, false),
            Step::Branch(id) => mark_branch(deps, &origin.design, id),
            Step::CloseForm => close_form(ui, deps),
            Step::FailForm(reason) => form_failed(ui, &reason),
            Step::Say(tone, message) => show_toast(ui, &message, kind_of(tone)),
            Step::Refresh => refresh(ui, deps),
            Step::Saved => raise(ui, VARIANT_SAVED),
        }
    }
}

/// Shows the form for `form` with the words in `view`, and switches the History tab to the
/// Variants view.
fn show_form(ui: &MainWindow, deps: &Deps, form: Form, view: &FormView) {
    let mode = form.code();
    deps.page.borrow_mut().form = form;
    let model = ui.global::<VariantsModel>();
    model.set_form_error(SharedString::new());
    model.set_form_title(view.title.as_str().into());
    model.set_form_hint(view.hint.as_str().into());
    model.set_form_ok(view.ok.into());
    model.set_form_name(view.name.as_str().into());
    model.set_form_note(view.note.as_str().into());
    model.set_form_mode(mode);
    model.set_view(HistoryView::Variants.index());
}

fn close_form(ui: &MainWindow, deps: &Deps) {
    deps.page.borrow_mut().form = Form::Closed;
    let model = ui.global::<VariantsModel>();
    model.set_form_mode(0);
    model.set_form_error(SharedString::new());
}

/// Puts `reason` under the form's fields and leaves the form open.
fn form_failed(ui: &MainWindow, reason: &str) {
    ui.global::<VariantsModel>().set_form_error(reason.into());
}

/// The variant with `key` in the list on screen. A key that is not there (the variant was
/// deleted elsewhere) says so and reads the list again.
fn find_variant(ui: &MainWindow, deps: &Rc<Deps>, key: &str) -> Option<VariantSummary> {
    let found = key.parse::<i64>().ok().and_then(|id| {
        deps.page
            .borrow()
            .list
            .iter()
            .find(|variant| variant.variant_id == id)
            .cloned()
    });
    if found.is_none() {
        show_toast(ui, VARIANT_GONE_TEXT, MessageKind::Info);
        refresh(ui, deps);
    }
    found
}

/// The variants a new name must not repeat, as last listed by the list job. It reads no SQL
/// on the UI thread.
fn known_variants(deps: &Deps) -> Vec<VariantSummary> {
    deps.page.borrow().list.clone()
}

// --- opening the forms -----------------------------------------------------------------------

/// What opening the save form needs from the editor.
struct SavePlan {
    uuid: String,
    /// The design epoch the form is opened at, see [`Form::Save`].
    epoch: u64,
    step: Option<StepInfo>,
}

fn prepare_save(state: &EditorState, step: Option<usize>) -> Result<SavePlan, String> {
    let identity = identity_of(state);
    let uuid = identity.uuid.ok_or_else(|| NO_DESIGN_TEXT.to_owned())?;
    let step = step
        .map(|number| step_info(&state.session, number))
        .transpose()?;
    Ok(SavePlan {
        uuid,
        epoch: identity.epoch,
        step,
    })
}

/// Opens the save form. `position` is the history step to save (the History tab's row
/// button), or negative for the design as it is now.
pub(super) fn begin_save(ui: &MainWindow, deps: &Rc<Deps>, position: i32) {
    if !form_may_open(ui, deps) {
        return;
    }
    let Some(plan) = deps.with_state(|state| prepare_save(state, usize::try_from(position).ok()))
    else {
        show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
        return;
    };
    let plan = match plan {
        Ok(plan) => plan,
        Err(reason) => {
            show_toast(ui, &reason, MessageKind::Info);
            return;
        }
    };
    adopt_open_design(ui, deps);
    let name = rows::default_name(&store::entries(&known_variants(deps)));
    let step = plan.step.as_ref();
    let view = form::save_view(
        step.map(|info| (info.number, info.label.as_str())),
        name.clone(),
    );
    let form = Form::Save {
        position: step.map(|info| info.number),
        revision: step.and_then(|info| info.revision),
        design: (plan.uuid, plan.epoch),
        offered: name,
    };
    show_form(ui, deps, form, &view);
}

pub(super) fn begin_rename(ui: &MainWindow, deps: &Rc<Deps>, key: &str) {
    if !form_may_open(ui, deps) {
        return;
    }
    if let Some(variant) = find_variant(ui, deps, key) {
        let form = Form::Rename(variant.variant_id);
        show_form(ui, deps, form, &form::rename_view(&store::entry(&variant)));
    }
}

pub(super) fn begin_note(ui: &MainWindow, deps: &Rc<Deps>, key: &str) {
    if !form_may_open(ui, deps) {
        return;
    }
    if let Some(variant) = find_variant(ui, deps, key) {
        let form = Form::Note(variant.variant_id);
        show_form(ui, deps, form, &form::note_view(&store::entry(&variant)));
    }
}

pub(super) fn begin_delete(ui: &MainWindow, deps: &Rc<Deps>, key: &str) {
    if !form_may_open(ui, deps) {
        return;
    }
    if let Some(variant) = find_variant(ui, deps, key) {
        let form = Form::Delete(variant.variant_id);
        show_form(ui, deps, form, &form::delete_view(&store::entry(&variant)));
    }
}

pub(super) fn cancel_form(ui: &MainWindow, deps: &Rc<Deps>) {
    close_form(ui, deps);
}

// --- the form's confirm button -----------------------------------------------------------------

/// The form's confirm button: does what the form is for.
pub(super) fn submit_form(ui: &MainWindow, deps: &Rc<Deps>) {
    if deps.page.borrow().busy {
        return;
    }
    let form = deps.page.borrow().form.clone();
    match form {
        Form::Closed => {}
        Form::Save {
            position,
            revision,
            design,
            ..
        } => save(ui, deps, position, revision, (&design.0, design.1)),
        Form::Rename(id) => rename(ui, deps, id),
        Form::Note(id) => change_note(ui, deps, id),
        Form::Delete(id) => remove(ui, deps, id),
    }
}

fn save(
    ui: &MainWindow,
    deps: &Rc<Deps>,
    position: Option<usize>,
    revision: Option<u64>,
    opened_for: (&str, u64),
) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let model = ui.global::<VariantsModel>();
    let name = match rows::clean_name(model.get_form_name().as_str()) {
        Ok(name) => name,
        Err(reason) => return model.set_form_error(reason.into()),
    };
    let note = match rows::clean_note(model.get_form_note().as_str()) {
        Ok(note) => note,
        Err(reason) => return model.set_form_error(reason.into()),
    };
    let Some(open) = deps.now() else {
        return model.set_form_error(EDITOR_BUSY_TEXT.into());
    };
    let step = position.map(|position| (position, revision));
    let Some(captured) =
        deps.with_state(|state| capture_for_save(&state.session, &open, step, opened_for))
    else {
        return model.set_form_error(EDITOR_BUSY_TEXT.into());
    };
    let Captured {
        uuid,
        epoch,
        design,
        is_current,
    } = match captured {
        Ok(captured) => captured,
        Err(reason) => return model.set_form_error(reason.into()),
    };
    let parent = deps.page.borrow().branch.get(&uuid, epoch);
    let Some(extras) = deps.with_state(|state| state.file_extras.clone()) else {
        return model.set_form_error(EDITOR_BUSY_TEXT.into());
    };
    let Some(origin) = start_operation(ui, deps) else {
        return;
    };
    model.set_form_error(SharedString::new());
    let now = unix_now();
    let done = landing(
        deps,
        "The variant could not be saved",
        move |ui: &MainWindow, deps, answer| finish_save(ui, deps, &origin, is_current, answer),
    );
    let Some(vault) = vault_desk::vault() else {
        return done(ui, Err(Lost::Closed));
    };
    run_in_background(
        "variant-save",
        ui,
        move || {
            let picture = capture::picture_png(&design);
            vault.write(|db| {
                let text = store::variant_text(&design, &extras, db)?;
                store::save(
                    db,
                    &store::SaveRequest {
                        uuid: &uuid,
                        name: store::VariantName::Typed(&name),
                        note: note.as_deref(),
                        design_text: &text,
                        picture_png: picture.as_deref(),
                        parent,
                        now,
                    },
                )
            })
        },
        done,
    );
}

/// [`save`]'s continuation; `origin` is where the save started and `is_current` whether it kept
/// the design as it stands. What the answer does is [`after_save`]'s decision.
fn finish_save(
    ui: &MainWindow,
    deps: &Rc<Deps>,
    origin: &Origin,
    is_current: bool,
    answer: Result<SavedVariant, String>,
) {
    let landing = after_save(deps.standing(origin), is_current, answer);
    carry_out(ui, deps, origin, landing);
}

fn rename(ui: &MainWindow, deps: &Rc<Deps>, id: i64) {
    let model = ui.global::<VariantsModel>();
    let name = match rows::clean_name(model.get_form_name().as_str()) {
        Ok(name) => name,
        Err(reason) => return model.set_form_error(reason.into()),
    };
    let Some(origin) = start_operation(ui, deps) else {
        return;
    };
    vault_desk::write(
        ui,
        move |vault| vault.write(|db| store::rename(db, id, &name)),
        landing(
            deps,
            "The variant could not be renamed",
            move |ui: &MainWindow, deps, answer| {
                finish_edit(ui, deps, &origin, RENAMED_TEXT, answer);
            },
        ),
    );
}

fn change_note(ui: &MainWindow, deps: &Rc<Deps>, id: i64) {
    let model = ui.global::<VariantsModel>();
    let note = match rows::clean_note(model.get_form_note().as_str()) {
        Ok(note) => note,
        Err(reason) => return model.set_form_error(reason.into()),
    };
    let Some(origin) = start_operation(ui, deps) else {
        return;
    };
    let message = if note.is_some() {
        NOTE_SAVED_TEXT
    } else {
        NOTE_CLEARED_TEXT
    };
    vault_desk::write(
        ui,
        move |vault| vault.write(|db| store::set_note(db, id, note.as_deref())),
        landing(
            deps,
            "The note could not be saved",
            move |ui: &MainWindow, deps, answer| {
                finish_edit(ui, deps, &origin, message, answer);
            },
        ),
    );
}

fn remove(ui: &MainWindow, deps: &Rc<Deps>, id: i64) {
    let Some(origin) = start_operation(ui, deps) else {
        return;
    };
    vault_desk::write(
        ui,
        move |vault| vault.write(|db| store::delete(db, id)),
        landing(
            deps,
            "The variant could not be deleted",
            move |ui: &MainWindow, deps, answer: Result<(), String>| {
                // The branch forgets the variant once it is really gone.
                if delete_forgets_branch(deps.standing(&origin), answer.is_ok()) {
                    deps.page.borrow_mut().branch.forget(id);
                }
                finish_edit(ui, deps, &origin, DELETED_TEXT, answer);
            },
        ),
    );
}

/// The continuation of a rename, a note change or a delete. What the answer does is
/// [`after_edit`]'s decision.
fn finish_edit(
    ui: &MainWindow,
    deps: &Rc<Deps>,
    origin: &Origin,
    message: &str,
    answer: Result<(), String>,
) {
    let landing = after_edit(deps.standing(origin), message, answer);
    carry_out(ui, deps, origin, landing);
}

// --- opening a variant -----------------------------------------------------------------------

/// How putting a variant in place ended.
enum Placed {
    /// The open design is the variant now; `material_note` is what its material warns of.
    Done { material_note: Option<String> },
    /// It already was the same.
    AlreadyThere,
    /// It could not be done, with a sentence for the cutter.
    Refused(String),
}

/// Makes the open design the variant's, as one undo step worded `Open variant "<name>"`, and
/// installs the material it brings once the edit was accepted. The caller has checked that the
/// design is still the one the click was made on.
///
/// The selected tier row follows its tier through the change, as it does through an Undo: a
/// variant that replaces the tier list leaves no row to follow, one that changes only the
/// material or the rough keeps the selection where it was.
fn put_in_place(
    ui: &MainWindow,
    deps: &Deps,
    variant: Design,
    data: Option<CustomMaterialSnapshot>,
    name: &str,
) -> Placed {
    let catalog = RenderContext::custom_catalog(&deps.render_ctx);
    let Ok(mut state) = deps.state.try_borrow_mut() else {
        return Placed::Refused(EDITOR_BUSY_TEXT.to_owned());
    };
    let opened = match open_into(&mut state, &catalog, variant, data, name) {
        Ok(Some(opened)) => opened,
        Ok(None) => return Placed::AlreadyThere,
        Err(reason) => return Placed::Refused(reason),
    };
    let mut material_note = None;
    if let Some(install) = opened.install {
        // The context's guard ends with this statement: the refresh below locks it itself.
        let restored: RestoredMaterial = install_restored(
            &mut RenderContext::lock(&deps.render_ctx),
            state.design.girdle_diameter_mm,
            install,
            PHYSICS_COLOR_UI,
        );
        material_note = restored.warning().map(str::to_owned);
        if let Some(name) = &restored.color_conflict {
            ui.global::<PhysicscolorModel>()
                .set_color_conflict_name(name.as_str().into());
        }
        if let Some(material) = restored.embedded {
            state.file_extras.add_embedded_material(material);
        }
    }
    refresh_after_renumbering_move(
        ui,
        &deps.render_ctx,
        &deps.preview_state,
        &deps.solid_last_solved,
        &state,
        &HistoryMove::new(opened.change, opened.renumbering),
    );
    Placed::Done { material_note }
}

/// "Open" on a row: replaces the open design with the variant.
pub(super) fn open_variant(ui: &MainWindow, deps: &Rc<Deps>, key: &str) {
    if is_busy(ui, deps) || !ui.global::<GuideModel>().invoke_allows_history() {
        return;
    }
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(variant) = find_variant(ui, deps, key) else {
        return;
    };
    let Some(identity) = deps.with_state(identity_of) else {
        show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
        return;
    };
    let Some(uuid) = identity.uuid else {
        show_toast(ui, NO_DESIGN_TEXT, MessageKind::Info);
        return;
    };
    let Some(origin) = start_operation(ui, deps) else {
        return;
    };
    let id = variant.variant_id;
    vault_desk::read(
        ui,
        // The page's ticket decides whether the answer still counts.
        Asked::always(),
        move |vault| {
            vault
                .read(|db| store::load_stored(db, &uuid, id))
                .map_err(|problem| problem.to_string())
        },
        landing(
            deps,
            "The variant could not be opened",
            move |ui: &MainWindow, deps, answer| finish_open(ui, deps, &origin, answer),
        ),
    );
}

/// Remembers that the open design, `design`, now comes from the variant `id`.
fn mark_branch(deps: &Deps, design: &OpenDesign, id: i64) {
    if let Some(uuid) = design.uuid.as_deref() {
        deps.page
            .borrow_mut()
            .branch
            .set(uuid, design.epoch, id);
    }
}

/// [`open_variant`]'s continuation; `origin` is where the click was made. Nothing of the
/// variant's material is looked at before the design is known to be the one of the click.
fn finish_open(
    ui: &MainWindow,
    deps: &Rc<Deps>,
    origin: &Origin,
    answer: Result<store::Loaded, String>,
) {
    if !deps.page.borrow().is_current(origin.ticket) {
        return;
    }
    set_busy(ui, deps, false);
    let store::Loaded {
        summary,
        design,
        material,
        notes,
    } = match answer {
        Ok(loaded) => loaded,
        Err(reason) => {
            show_toast(ui, &reason, MessageKind::Error);
            refresh(ui, deps);
            return;
        }
    };
    let now = deps.now();
    let refusal = origin.open_refusal(deps.page.borrow().ticket(), now.as_ref());
    if let Some(reason) = refusal {
        show_toast(ui, reason, MessageKind::Warning);
        return refresh(ui, deps);
    }
    let name = &summary.name;
    match put_in_place(ui, deps, design, material, name) {
        Placed::Done { material_note } => {
            mark_branch(deps, &origin.design, summary.variant_id);
            let said = [notes.as_str(), material_note.as_deref().unwrap_or_default()];
            let (message, warns) = with_notes(&opened_text(name), &said);
            let kind = if warns {
                MessageKind::Warning
            } else {
                MessageKind::Success
            };
            show_toast(ui, &message, kind);
        }
        Placed::AlreadyThere => {
            mark_branch(deps, &origin.design, summary.variant_id);
            let (message, warns) = with_notes(&already_same_text(name), &[notes.as_str()]);
            let kind = if warns {
                MessageKind::Warning
            } else {
                MessageKind::Info
            };
            show_toast(ui, &message, kind);
        }
        Placed::Refused(reason) => {
            // Nothing was applied: read the list again, which also starts the page over when
            // another design is open by now.
            show_toast(ui, &reason, MessageKind::Warning);
            return refresh(ui, deps);
        }
    }
    publish(ui, deps);
}
