//! What a Save or Done of the Color Pattern dialog stores, and what its success may still say.

use pleochroma_cut_core::material::pattern::ColorPattern;
use pleochroma_editor::color_pattern::{
    records::pattern_save_records,
    session::{Close, PatternTarget},
    text,
};
use pleochroma_web_core::custom_material_store::stored_with_pattern;
use slint::{ComponentHandle, SharedString};

use crate::{
    GuideModel,
    app::{
        Ctx,
        push::{MessageKind, push_settings, show_message},
    },
    editor::{
        inspector::{finish_no_tier, refresh},
        stone::{Commit, commit_on_source},
    },
    storage::custom_materials,
};

use super::{Effect, close, push, raise_event, stage, with_open};

/// The open lesson and its step; `None` while no lesson is open.
type LessonStep = Option<(SharedString, i32)>;

/// What a material save in flight was started with.
struct MaterialSave {
    /// The material's name.
    name: String,
    /// The pattern being written: the draft as it was saved.
    pattern: ColorPattern,
    /// What the dialog does once the draft is stored.
    close_after: Option<Close>,
    /// The effects that follow the store.
    after: Vec<Effect>,
    /// The dialog that saved.
    dialog: u64,
    /// Where the lesson stood.
    lesson: LessonStep,
}

fn lesson_step(ctx: &Ctx) -> LessonStep {
    let ui = ctx.ui.upgrade()?;
    let guide = ui.global::<GuideModel>();
    guide
        .get_open()
        .then(|| (guide.get_guide_id(), guide.get_step_index()))
}

/// Runs the save effects: the effects before the store, then the store itself, then the rest
/// once it succeeded. A failed store shows the error and raises nothing.
pub(super) fn run(
    ctx: &Ctx,
    target: &PatternTarget,
    pattern: ColorPattern,
    close_after: Option<Close>,
    effects: &[Effect],
) {
    let store_at = effects
        .iter()
        .position(|effect| matches!(effect, Effect::StoreMaterialPattern | Effect::DesignEdit));
    let Some(store_at) = store_at else {
        return;
    };
    for effect in &effects[..store_at] {
        if let Effect::Raise(name) = effect {
            raise_event(ctx, name);
        }
    }
    let after = effects[store_at + 1..].to_vec();
    match target {
        PatternTarget::Material { name } => {
            let Some(dialog) = with_open(|open| open.id) else {
                return;
            };
            let save = MaterialSave {
                name: name.clone(),
                pattern,
                close_after,
                after,
                dialog,
                lesson: lesson_step(ctx),
            };
            save_material(ctx, save);
        }
        PatternTarget::Stone => save_stone(ctx, &pattern, close_after, &after),
    }
}

/// Done: the pattern goes to the stone the dialog opened on, as one undo step. A stone that
/// changed since keeps the dialog open; a pattern the stone already has only closes it.
fn save_stone(ctx: &Ctx, pattern: &ColorPattern, close_after: Option<Close>, after: &[Effect]) {
    let Some(source) = with_open(|open| open.stone_source.clone()).flatten() else {
        return;
    };
    match commit_on_source(ctx, &source, pattern.clone()) {
        Commit::Applied => {
            let _ = with_open(|open| open.session.saved(pattern));
            finish_no_tier(ctx);
            announce(ctx, text::SAVED_TO_STONE, after, true);
            leave(ctx, close_after);
        }
        Commit::Unchanged => {
            let _ = with_open(|open| open.session.saved(pattern));
            leave(ctx, close_after);
        }
        Commit::Stale(message) => {
            show_message(ctx, MessageKind::Error, message);
            push::present(ctx);
        }
        Commit::Refused(message) => {
            show_message(ctx, MessageKind::Error, &message);
            push::present(ctx);
        }
    }
}

/// Writes the pattern into the custom material library (`IndexedDB`) and then into the page's
/// catalogue and records.
fn save_material(ctx: &Ctx, save: MaterialSave) {
    let Some((width, saving)) = with_open(|open| (open.stone_width_mm, open.saving)) else {
        return;
    };
    // A second write would expect the record the first one is about to replace.
    if saving {
        show_message(
            ctx,
            MessageKind::Info,
            "The earlier save is still being written. Save again in a moment.",
        );
        return;
    }
    let records = {
        let app = ctx.state.borrow();
        app.custom_record(&save.name).cloned().map_or_else(
            || {
                Err(format!(
                    "Save the material '{}' before giving it a color pattern.",
                    save.name
                ))
            },
            |existing| {
                pattern_save_records(&existing.record, &save.pattern, width)
                    .map(|saved| (stored_with_pattern(&existing, saved), existing))
            },
        )
    };
    let (written, existing) = match records {
        Ok(records) => records,
        Err(error) => {
            show_message(ctx, MessageKind::Error, &error);
            push::present(ctx);
            return;
        }
    };
    let _ = with_open(|open| open.saving = true);
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        match custom_materials::put(&written, Some(&existing)).await {
            Ok(committed) => {
                crate::editor::material_editor::follow_store(&ctx, &save.name, Some(&committed));
                crate::editor::material_editor::pattern_changed(&ctx);
                stored_material(&ctx, &save);
            }
            Err(refusal) => {
                let _ = with_open(|open| {
                    if open.id == save.dialog {
                        open.saving = false;
                    }
                });
                crate::editor::material_editor::refused(&ctx, &refusal);
                push::present(&ctx);
            }
        }
    });
}

/// The library holds `save`'s pattern now. The page takes that over whatever became of the
/// dialog; only a dialog that still holds the stored draft is told and closed.
fn stored_material(ctx: &Ctx, save: &MaterialSave) {
    refresh(ctx);
    if let Some(ui) = ctx.ui.upgrade() {
        push_settings(&ui, &ctx.state.borrow());
    }
    crate::views::request_refresh(ctx);
    crate::render::request_sync(ctx);
    let current = with_open(|open| {
        if open.id != save.dialog {
            return false;
        }
        open.saving = false;
        open.session.saved(&save.pattern);
        !open.session.dirty()
    })
    .unwrap_or(false);
    if !current {
        push::present(ctx);
        return;
    }
    let same_step = lesson_step(ctx) == save.lesson;
    announce(
        ctx,
        &text::saved_to_material(&save.name),
        &save.after,
        same_step,
    );
    leave(ctx, save.close_after);
}

/// The effects after a store: the lesson's events when `credit`, and the toast.
fn announce(ctx: &Ctx, toast: &str, after: &[Effect], credit: bool) {
    for effect in after {
        match effect {
            Effect::Raise(name) if credit => raise_event(ctx, name),
            Effect::Toast => show_message(ctx, MessageKind::Success, toast),
            Effect::Raise(_) | Effect::StoreMaterialPattern | Effect::DesignEdit => {}
        }
    }
}

/// Closes the dialog after a Save that asks for it, else shows it again.
fn leave(ctx: &Ctx, close_after: Option<Close>) {
    if close_after == Some(Close::AfterSave) {
        close(ctx);
    } else {
        push::present(ctx);
        stage::refresh(ctx);
    }
}
