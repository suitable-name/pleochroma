//! Per-facet and tier-wide index editing from the Tier tab, and the tier's cheater offset
//! and note: every action is one undoable edit through `EditorSession`, on the tier the form
//! has loaded. A typed offset or note waits in a [`TypedDraft`] until Enter, "Set", leaving
//! the field or another action applies it.

use super::finish;
use crate::{
    AppWindow, InspectorModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::edit::Dirty,
};
use pleochroma_cut_core::{Edit, EditError};
use pleochroma_editor::EditorSession;
use pleochroma_web_core::{
    rows::facet_position,
    tier_text::{Target, TierText, hold_text, shown_text, target_of},
    typed_draft::TypedDraft,
    typed_forms::{cheater_offset, rotation_teeth, tier_note},
};
use slint::{ComponentHandle, SharedString};
use std::{cell::RefCell, collections::BTreeSet};

/// Said when the tier is gone before its typed offset or note was applied.
const TEXT_DROPPED: &str = "The tier is gone, so the text typed for it was dropped.";

/// The offset and the note typed and not applied yet, and what the two fields show of the
/// design now.
#[derive(Default)]
struct Annotations {
    cheater: TypedDraft<TierText>,
    note: TypedDraft<TierText>,
    shown: Option<(TierText, TierText)>,
}

/// Which of the two fields.
#[derive(Clone, Copy)]
enum Field {
    Cheater,
    Note,
}

impl Annotations {
    const fn draft(&mut self, field: Field) -> &mut TypedDraft<TierText> {
        match field {
            Field::Cheater => &mut self.cheater,
            Field::Note => &mut self.note,
        }
    }

    /// Keeps `text` for the tier the field shows, if it shows one.
    fn hold(&mut self, field: Field, text: &str) {
        let Some((cheater, note)) = self.shown.clone() else {
            return;
        };
        let owner = match field {
            Field::Cheater => cheater,
            Field::Note => note,
        };
        hold_text(self.draft(field), owner, text);
    }
}

thread_local! {
    static TYPED: RefCell<Annotations> = RefCell::default();
}

/// Shows the typed text, else the design's, in both fields. `None`: no tier is loaded.
pub(super) fn show_annotations(model: &InspectorModel<'_>, shown: Option<(TierText, TierText)>) {
    let (cheater, note) = TYPED.with_borrow_mut(|typed| {
        typed.shown = shown;
        if let Some((cheater, note)) = typed.shown.clone() {
            (
                shown_text(&mut typed.cheater, &cheater),
                shown_text(&mut typed.note, &note),
            )
        } else {
            typed.cheater.discard();
            typed.note.discard();
            (String::new(), String::new())
        }
    });
    // Written only when it differs, so the caret stays.
    if model.get_cheater_text().as_str() != cheater {
        model.set_cheater_text(cheater.into());
    }
    if model.get_note_text().as_str() != note {
        model.set_note_text(note.into());
    }
}

/// Applies the offset and the note that are typed and not applied. `false`: one was refused.
pub fn settle_annotations(ctx: &Ctx) -> bool {
    settle_field(ctx, Field::Cheater) && settle_field(ctx, Field::Note)
}

fn discard(field: Field) {
    TYPED.with_borrow_mut(|typed| typed.draft(field).discard());
}

fn settle_field(ctx: &Ctx, field: Field) -> bool {
    let held = TYPED.with_borrow_mut(|typed| {
        typed
            .draft(field)
            .held()
            .map(|(owner, text)| (owner.clone(), text.to_owned()))
    });
    let Some((owner, text)) = held else {
        return true;
    };
    let target = {
        let Ok(app) = ctx.state.try_borrow() else {
            return true;
        };
        let Some(state) = app.design.as_ref() else {
            return true;
        };
        target_of(&owner, app.design_epoch, &state.session.design)
    };
    let tier = match target {
        Target::OtherDesign => {
            discard(field);
            return true;
        }
        Target::TierGone => {
            discard(field);
            show_message(ctx, MessageKind::Info, TEXT_DROPPED);
            return true;
        }
        Target::Tier(tier) => tier,
    };
    let action = match field {
        Field::Cheater => match cheater_offset(&text) {
            Ok(offset) => Action::Cheater(offset),
            Err(message) => {
                show_message(ctx, MessageKind::Error, &message);
                return false;
            }
        },
        Field::Note => Action::Note(tier_note(&text)),
    };
    // No borrow of the drafts here: the edit refreshes the fields.
    let applied = run(ctx, tier, action);
    if applied {
        discard(field);
    }
    applied
}

/// What one facet-level action does to the tier.
enum Action {
    /// Detach or reattach one occurrence.
    ToggleDetach(f32),
    /// Remove one occurrence (a complete orbit unit goes with it).
    Remove(f32),
    /// Add one occurrence, expanded to its orbit.
    Add(f64),
    /// Rotate every position by this many teeth.
    Rotate(f64),
    /// Mirror every position across the symmetry axis.
    Mirror,
    /// Set (or clear) the cheater offset in degrees.
    Cheater(Option<f64>),
    /// Set (or clear) the tier's note.
    Note(Option<String>),
}

/// The exact `f64` position of the chip whose `f32` is `position` (the chips carry an
/// `f32`, which is not the tier's own `f64` for a fractional position like 13.71).
fn exact_position(session: &EditorSession, tier: usize, position: f32) -> f64 {
    session
        .design
        .tiers
        .get(tier)
        .and_then(|t| {
            t.indices
                .iter()
                .chain(&t.detached)
                .copied()
                .find(|&p| pleochroma::cast::f64_to_f32(p).to_bits() == position.to_bits())
        })
        .unwrap_or_else(|| f64::from(position))
}

/// Applies `action` to tier `tier`.
fn apply(session: &mut EditorSession, tier: usize, action: Action) -> Result<(), EditError> {
    match action {
        Action::ToggleDetach(position) => {
            let position = exact_position(session, tier, position);
            let detached = session
                .design
                .tiers
                .get(tier)
                .is_some_and(|t| t.detached.contains(&position));
            let edit = if detached {
                session.design.reattach_orbit_member(tier, position)?
            } else {
                session.design.detach_orbit_member(tier, position)?
            };
            session.apply(edit).map(|_| ())
        }
        Action::Remove(position) => {
            let position = exact_position(session, tier, position);
            let edit = session.design.remove_orbit_member(tier, position)?;
            session.apply(edit).map(|_| ())
        }
        Action::Add(position) => {
            let edit = session.design.add_orbit_member(tier, position)?;
            session.apply(edit).map(|_| ())
        }
        Action::Rotate(teeth) => {
            let edit = session.design.rotate_indices(tier, teeth)?;
            session.apply(edit).map(|_| ())
        }
        Action::Mirror => session.mirror_indices(tier).map(|_| ()),
        Action::Cheater(offset_deg) => session
            .apply(Edit::SetCheaterOffset {
                index: tier,
                offset_deg,
            })
            .map(|_| ()),
        Action::Note(note) => session
            .apply(Edit::SetTierNote { index: tier, note })
            .map(|_| ()),
    }
}

/// The tier the form has loaded.
fn loaded_tier(ctx: &Ctx) -> Option<usize> {
    let ui = ctx.ui.upgrade()?;
    usize::try_from(ui.global::<InspectorModel>().get_loaded_tier_index()).ok()
}

/// [`run`] on the loaded tier.
fn run_loaded(ctx: &Ctx, action: Action) -> bool {
    loaded_tier(ctx).is_some_and(|tier| run(ctx, tier, action))
}

/// Runs `action` on tier `tier` and ends the edit, or says why it failed.
fn run(ctx: &Ctx, tier: usize, action: Action) -> bool {
    // A cheater offset or a note is a cutting-sheet annotation: no mast moves.
    let dirty = match action {
        Action::Cheater(_) | Action::Note(_) => Dirty::Tiers(BTreeSet::new()),
        _ => Dirty::one(tier),
    };
    let (result, step_warning) = {
        let mut app = ctx.state.borrow_mut();
        let Some(design_state) = app.design.as_mut() else {
            return false;
        };
        // An added facet whose symmetry order does not divide the gear lands between the teeth
        // of the index wheel; the sentence follows the edit.
        let step_warning = if matches!(action, Action::Add(_)) {
            design_state.session.orbit_step_warning()
        } else {
            None
        };
        (apply(&mut design_state.session, tier, action), step_warning)
    };
    match result {
        Ok(()) => {
            finish(ctx, dirty);
            if let Some(sentence) = step_warning {
                show_message(ctx, MessageKind::Warning, sentence);
            }
            true
        }
        Err(e) => {
            show_message(ctx, MessageKind::Error, &e.to_string());
            false
        }
    }
}

fn facet_add(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<InspectorModel>();
    let text = model.get_new_facet_position();
    if text.trim().is_empty() {
        return;
    }
    match facet_position(&text) {
        Ok(position) => {
            if run_loaded(ctx, Action::Add(position)) {
                model.set_new_facet_position(SharedString::new());
            }
        }
        Err(error) => show_message(ctx, MessageKind::Error, &error),
    }
}

fn rotate(ctx: &Ctx, direction: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let text = ui.global::<InspectorModel>().get_rotate_by_text();
    match rotation_teeth(&text) {
        Ok(teeth) => {
            run_loaded(ctx, Action::Rotate(teeth * f64::from(direction)));
        }
        Err(message) => show_message(ctx, MessageKind::Error, &message),
    }
}

/// Enter or "Set": keeps what the field reads and applies it.
fn apply_typed(ctx: &Ctx, field: Field) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<InspectorModel>();
    let text = match field {
        Field::Cheater => model.get_cheater_text(),
        Field::Note => model.get_note_text(),
    };
    TYPED.with_borrow_mut(|typed| typed.hold(field, &text));
    let _ = settle_annotations(ctx);
}

/// Registers the facet-level callbacks.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<InspectorModel>();
    let c = ctx.clone();
    model.on_facet_toggle_detach(move |position| {
        if crate::editor::settle_typed(&c) {
            run_loaded(&c, Action::ToggleDetach(position));
        }
    });
    let c = ctx.clone();
    model.on_facet_remove(move |position| {
        if crate::editor::settle_typed(&c) {
            run_loaded(&c, Action::Remove(position));
        }
    });
    let c = ctx.clone();
    model.on_facet_add(move || {
        if crate::editor::settle_typed(&c) {
            facet_add(&c);
        }
    });
    let c = ctx.clone();
    model.on_rotate(move |direction| {
        if crate::editor::settle_typed(&c) {
            rotate(&c, direction);
        }
    });
    let c = ctx.clone();
    model.on_mirror(move || {
        if crate::editor::settle_typed(&c) {
            run_loaded(&c, Action::Mirror);
        }
    });
    let c = ctx.clone();
    model.on_apply_cheater(move || apply_typed(&c, Field::Cheater));
    let c = ctx.clone();
    model.on_apply_note(move || apply_typed(&c, Field::Note));
    model.on_cheater_typed(|text| {
        TYPED.with_borrow_mut(|typed| typed.hold(Field::Cheater, &text));
    });
    model.on_note_typed(|text| {
        TYPED.with_borrow_mut(|typed| typed.hold(Field::Note, &text));
    });
    let c = ctx.clone();
    model.on_annotation_left(move || {
        let _ = settle_annotations(&c);
    });
}
