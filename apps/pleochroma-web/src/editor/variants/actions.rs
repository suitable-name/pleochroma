//! What the buttons of the Variants view do: save, rename, change a note, delete and open.
//!
//! Comparing two designs is in [`super::compare`].
//!
//! Every function runs on the page thread. The ones that need the library start a job with
//! `spawn_local` and finish in a continuation; `VariantsModel.busy` is on from the click
//! until the continuation runs. No `RefCell` borrow is held across an `.await` or a call
//! into Slint.

mod open;

use super::{
    Identity, forget_design, is_busy, open_design, refresh, set_busy, standing, start_operation,
    texts, unix_now, with_page,
};
use crate::{
    InspectorModel, VariantsModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        state::WebApp,
    },
    editor::guide::raise,
};
pub(super) use open::open_variant;
pub use open::save_design;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    guide::{HistoryView, solving_events::VARIANT_SAVED},
    variants::{
        capture::{self, Captured, StepInfo, capture_for_save, step_info},
        form::{self, Form, FormView},
        landing::{Landing, Step, Tone, after_edit, after_save},
        origin::{Origin, delete_forgets_branch},
        rows::{self, SavedVariant, VariantEntry},
    },
};
use pleochroma_vault::model::design_variant::NewVariant;
use pleochroma_web_core::solve::{SolveResponse, solve_design, to_solved_tiers};
use slint::{ComponentHandle, SharedString};
use std::sync::atomic::AtomicBool;

// --- the form -------------------------------------------------------------------------------

/// Shows the form for `form` with the words in `view`, and switches the History tab to the
/// Variants view.
fn show_form(ctx: &Ctx, form: Form, view: &FormView) {
    let mode = form.code();
    with_page(|page| page.form = form);
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<VariantsModel>();
    model.set_form_error(SharedString::new());
    model.set_form_title(view.title.as_str().into());
    model.set_form_hint(view.hint.as_str().into());
    model.set_form_ok(view.ok.into());
    model.set_form_name(view.name.as_str().into());
    model.set_form_note(view.note.as_str().into());
    model.set_form_mode(mode);
    ui.global::<InspectorModel>()
        .set_history_view(HistoryView::Variants.index());
}

fn close_form(ctx: &Ctx) {
    with_page(|page| page.form = Form::Closed);
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<VariantsModel>();
        model.set_form_mode(0);
        model.set_form_error(SharedString::new());
    }
}

/// Puts `reason` under the form's fields and leaves the form open.
fn form_failed(ctx: &Ctx, reason: &str) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<VariantsModel>().set_form_error(reason.into());
    }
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
fn carry_out(ctx: &Ctx, origin: &Origin, landing: Landing) {
    let form_open = with_page(|page| page.form != Form::Closed);
    for step in landing.steps(form_open) {
        match step {
            Step::Unlock => set_busy(ctx, false),
            Step::Branch(id) => {
                if let Some(uuid) = origin.design.uuid.as_deref() {
                    with_page(|page| page.branch.set(uuid, origin.design.epoch, id));
                }
            }
            Step::CloseForm => close_form(ctx),
            Step::FailForm(reason) => form_failed(ctx, &reason),
            Step::Say(tone, message) => show_message(ctx, kind_of(tone), &message),
            Step::Refresh => refresh(ctx),
            Step::Saved => raise(ctx, VARIANT_SAVED),
        }
    }
}

/// The variant with `key` in the list on screen. A key that is not there (the variant was
/// deleted elsewhere) says so and reads the list again.
fn find_variant(ctx: &Ctx, key: &str) -> Option<VariantEntry> {
    let id = key.parse::<i64>().ok();
    let found = with_page(|page| {
        id.and_then(|id| {
            page.list
                .iter()
                .find(|variant| variant.variant_id == id)
                .cloned()
        })
    });
    if found.is_none() {
        show_message(ctx, MessageKind::Info, texts::VARIANT_GONE_TEXT);
        refresh(ctx);
    }
    found
}

/// Starts a fresh page when the open design is not the one the page is about.
fn adopt_open_design(ctx: &Ctx, identity: &Identity) {
    let same = with_page(|page| page.is_about(identity));
    if !same {
        if let Some(ui) = ctx.ui.upgrade() {
            forget_design(&ui);
        }
        with_page(|page| {
            page.start_over(identity.uuid.clone().unwrap_or_default(), identity.epoch);
        });
    }
}

// --- opening the forms -----------------------------------------------------------------------

/// What opening the save form needs from the editor.
struct SavePlan {
    uuid: String,
    epoch: u64,
    step: Option<StepInfo>,
}

fn prepare_save(app: &WebApp, step: Option<usize>) -> Result<SavePlan, String> {
    let identity = Identity::of(app);
    let uuid = identity
        .uuid
        .ok_or_else(|| texts::NO_DESIGN_TEXT.to_owned())?;
    let state = app
        .design
        .as_ref()
        .ok_or_else(|| texts::NO_DESIGN_TEXT.to_owned())?;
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
pub(super) fn begin_save(ctx: &Ctx, position: i32) {
    if !crate::editor::settle_typed(ctx) {
        return;
    }
    if is_busy(ctx) {
        return;
    }
    let planned = {
        let Ok(app) = ctx.state.try_borrow() else {
            show_message(ctx, MessageKind::Info, texts::EDITOR_BUSY_TEXT);
            return;
        };
        let identity = Identity::of(&app);
        prepare_save(&app, usize::try_from(position).ok()).map(|plan| (identity, plan))
    };
    let (identity, plan) = match planned {
        Ok(pair) => pair,
        Err(reason) => {
            show_message(ctx, MessageKind::Info, &reason);
            return;
        }
    };
    adopt_open_design(ctx, &identity);
    let name = with_page(|page| rows::default_name(&page.list));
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
    show_form(ctx, form, &view);
}

pub(super) fn begin_rename(ctx: &Ctx, key: &str) {
    if is_busy(ctx) {
        return;
    }
    if let Some(variant) = find_variant(ctx, key) {
        let form = Form::Rename(variant.variant_id);
        show_form(ctx, form, &form::rename_view(&variant));
    }
}

pub(super) fn begin_note(ctx: &Ctx, key: &str) {
    if is_busy(ctx) {
        return;
    }
    if let Some(variant) = find_variant(ctx, key) {
        let form = Form::Note(variant.variant_id);
        show_form(ctx, form, &form::note_view(&variant));
    }
}

pub(super) fn begin_delete(ctx: &Ctx, key: &str) {
    if is_busy(ctx) {
        return;
    }
    if let Some(variant) = find_variant(ctx, key) {
        let form = Form::Delete(variant.variant_id);
        show_form(ctx, form, &form::delete_view(&variant));
    }
}

pub(super) fn cancel_form(ctx: &Ctx) {
    close_form(ctx);
}

// --- the form's confirm button ---------------------------------------------------------------

/// The form's confirm button: does what the form is for.
pub(super) fn submit_form(ctx: &Ctx) {
    if with_page(|page| page.busy) {
        return;
    }
    let form = with_page(|page| page.form.clone());
    match form {
        Form::Closed => {}
        Form::Save {
            position,
            revision,
            design,
            ..
        } => save(ctx, position, revision, (&design.0, design.1)),
        Form::Rename(id) => rename(ctx, id),
        Form::Note(id) => change_note(ctx, id),
        Form::Delete(id) => remove(ctx, id),
    }
}

/// The solved masts of `design` for its thumbnail, solved here on the page through the shared
/// browser solve; empty when the design does not solve.
fn thumbnail_masts(design: &Design) -> Vec<SolvedTier> {
    let SolveResponse::Solved(outcome) = solve_design(design, &AtomicBool::new(false)) else {
        return Vec::new();
    };
    outcome
        .solved
        .as_deref()
        .map_or_else(Vec::new, to_solved_tiers)
}

fn save(ctx: &Ctx, position: Option<usize>, revision: Option<u64>, opened_for: (&str, u64)) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<VariantsModel>();
    let name = match rows::clean_name(model.get_form_name().as_str()) {
        Ok(name) => name,
        Err(reason) => {
            model.set_form_error(reason.into());
            return;
        }
    };
    let note = match rows::clean_note(model.get_form_note().as_str()) {
        Ok(note) => note,
        Err(reason) => {
            model.set_form_error(reason.into());
            return;
        }
    };
    let Some(open) = open_design(ctx) else {
        model.set_form_error(texts::EDITOR_BUSY_TEXT.into());
        return;
    };
    let step = position.map(|position| (position, revision));
    let captured = {
        let Ok(app) = ctx.state.try_borrow() else {
            model.set_form_error(texts::EDITOR_BUSY_TEXT.into());
            return;
        };
        app.design
            .as_ref()
            .ok_or_else(|| texts::NO_DESIGN_TEXT.to_owned())
            .and_then(|state| capture_for_save(&state.session, &open, step, opened_for))
            .map(|captured| {
                // The cached masts of the open design serve its picture.
                let masts = captured
                    .is_current
                    .then(|| app.current_solved().map(<[SolvedTier]>::to_vec))
                    .flatten();
                // A variant is a file like any other: it carries its material's data.
                let file = app.design_file_material(&captured.design);
                (captured, masts, app.custom_materials.clone(), file)
            })
    };
    let (captured, masts, custom, file) = match captured {
        Ok(parts) => parts,
        Err(reason) => {
            model.set_form_error(reason.into());
            return;
        }
    };
    let Captured {
        uuid,
        epoch,
        design,
        is_current,
    } = captured;
    let parent = with_page(|page| page.branch.get(&uuid, epoch));
    let Some(origin) = start_operation(ctx) else {
        return;
    };
    model.set_form_error(SharedString::new());
    let c = ctx.clone();
    crate::platform::spawn_local(async move {
        let written =
            file.and_then(|file| capture::stored_text(&file.design, file.snapshot.as_ref()));
        let answer = match written {
            Ok(text) => {
                let masts = masts.unwrap_or_else(|| thumbnail_masts(&design));
                let picture = crate::library::thumbs::render_png(&design, &masts, &custom);
                let created_at = unix_now();
                let new = NewVariant {
                    name: &name,
                    parent_variant_id: parent,
                    note: note.as_deref(),
                    design_text: &text,
                    thumbnail_png: picture.as_deref(),
                    created_at,
                };
                crate::storage::library::save_variant(&uuid, &new)
                    .await
                    .map(|summary| SavedVariant {
                        id: summary.variant_id,
                        name: summary.name,
                    })
                    .map_err(|error| error.user_text())
            }
            Err(reason) => Err(reason),
        };
        finish_save(&c, &origin, is_current, answer);
    });
}

/// [`save`]'s continuation; `is_current` says whether it kept the design as it stands. What the
/// answer does is [`after_save`]'s decision.
fn finish_save(
    ctx: &Ctx,
    origin: &Origin,
    is_current: bool,
    answer: Result<SavedVariant, String>,
) {
    let landing = after_save(standing(ctx, origin), is_current, answer);
    carry_out(ctx, origin, landing);
}

fn rename(ctx: &Ctx, id: i64) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<VariantsModel>();
    let name = match rows::clean_name(model.get_form_name().as_str()) {
        Ok(name) => name,
        Err(reason) => {
            model.set_form_error(reason.into());
            return;
        }
    };
    let uuid = with_page(|page| page.uuid.clone());
    let Some(origin) = start_operation(ctx) else {
        return;
    };
    model.set_form_error(SharedString::new());
    let c = ctx.clone();
    crate::platform::spawn_local(async move {
        let answer = match crate::storage::library::rename_variant(&uuid, id, &name).await {
            Ok(true) => Ok(()),
            Ok(false) => Err(texts::VARIANT_GONE_TEXT.to_owned()),
            Err(error) => Err(error.user_text()),
        };
        finish_form_edit(&c, &origin, texts::RENAMED_TEXT, answer);
    });
}

fn change_note(ctx: &Ctx, id: i64) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<VariantsModel>();
    let note = match rows::clean_note(model.get_form_note().as_str()) {
        Ok(note) => note,
        Err(reason) => {
            model.set_form_error(reason.into());
            return;
        }
    };
    let uuid = with_page(|page| page.uuid.clone());
    let Some(origin) = start_operation(ctx) else {
        return;
    };
    model.set_form_error(SharedString::new());
    let message = if note.is_some() {
        texts::NOTE_SAVED_TEXT
    } else {
        texts::NOTE_CLEARED_TEXT
    };
    let c = ctx.clone();
    crate::platform::spawn_local(async move {
        let answer =
            match crate::storage::library::set_variant_note(&uuid, id, note.as_deref()).await {
                Ok(true) => Ok(()),
                Ok(false) => Err(texts::VARIANT_GONE_TEXT.to_owned()),
                Err(error) => Err(error.user_text()),
            };
        finish_form_edit(&c, &origin, message, answer);
    });
}

fn remove(ctx: &Ctx, id: i64) {
    let uuid = with_page(|page| page.uuid.clone());
    let Some(origin) = start_operation(ctx) else {
        return;
    };
    let c = ctx.clone();
    crate::platform::spawn_local(async move {
        let answer = match crate::storage::library::delete_variant(&uuid, id).await {
            Ok(true) => Ok(()),
            Ok(false) => Err(texts::VARIANT_GONE_TEXT.to_owned()),
            Err(error) => Err(error.user_text()),
        };
        // The branch forgets the variant once it is really gone.
        if delete_forgets_branch(standing(&c, &origin), answer.is_ok()) {
            with_page(|page| page.branch.forget(id));
        }
        finish_form_edit(&c, &origin, texts::DELETED_TEXT, answer);
    });
}

/// The continuation of a rename, a note change or a delete. What the answer does is
/// [`after_edit`]'s decision.
fn finish_form_edit(ctx: &Ctx, origin: &Origin, message: &str, answer: Result<(), String>) {
    let landing = after_edit(standing(ctx, origin), message, answer);
    carry_out(ctx, origin, landing);
}
