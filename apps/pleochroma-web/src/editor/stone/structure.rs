//! The Stone tab's Play-of-Color card (titled Schiller for labradorite): the design's own
//! play-of-color (`StoneRenderEffects::structure`).
//!
//! Mirrors the desktop Stone tab's Play-of-Color card
//! (`apps/pleochroma-cut/ui/components/parameters_panel/structure_section.slint`, with
//! `structure_effects.rs` and `physics_effects_ui.rs` in `apps/pleochroma-cut`): the values and
//! every edit are the shared rules in `pleochroma_editor::structure_card`, so the browser shows
//! the same controls, the same material defaults and the same title as the desktop. Each click
//! applies one undoable `Edit::SetRenderEffects` through `pleochroma_editor::stone_look`
//! (`effects_edit`), switching the card on starting from the material's own default choice
//! (`structure_edited`); Reseed draws the next seed (`reseed`). A slider gesture writes every
//! move into the design and coalesces the gesture on the page clock into one undo step
//! (`STRUCTURE_SLIDER_KEY`); a gesture belongs to the design it started on
//! (`pleochroma_web_core::slider_gesture`). A finished edit ends in `finish_no_tier`, which re-sends the live
//! effects (`src/render/live/effects.rs`).
//!
//! The card's data comes from `pleochroma_web_core::stone_tab::structure_card` (the shared
//! rules over the material the design traces); [`card_state`] is the pure shown, title and
//! switch state over the design's own material, whose rule is
//! `pleochroma_web_core::stone_tab::structure_card_state`. Nothing here reads a clock of its
//! own (the time comes from the page), a file or a thread, so it runs the same on wasm32.

use crate::{
    AppWindow, StructureCardModel,
    app::{
        Ctx, coalesce_now,
        push::{MessageKind, show_message},
    },
    editor::inspector::{PushCtx, finish_no_tier, refresh},
};
use pleochroma_cut_core::{Design, StoneRenderEffects};
use pleochroma_editor::{
    manipulate::GestureAnchor,
    stone_look::effects_edit,
    structure_card::{self as shared, OWN_STRUCTURE_TEXT, PATTERN_LABELS, StructureControls},
};
use pleochroma_web_core::{
    slider_gesture::{Release, SliderGesture},
    stone_tab::{stone_material, structure_card, structure_card_state},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::Cell;

/// The coalescing key of one Play-of-Color card slider gesture: distinct from the look
/// sliders' keys, the Crystal Axis angle keys and the drag and nudge keys.
pub const STRUCTURE_SLIDER_KEY: u64 = 0x5354_4C4B_0000_0005;

thread_local! {
    /// The card's slider gesture.
    static STRUCTURE_GESTURE: Cell<SliderGesture<()>> = const { Cell::new(SliderGesture::Idle) };
}

/// The card's shown, title and switch state: the shared rule over `design`'s own material
/// (`pleochroma_web_core::stone_tab::structure_card_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CardState {
    /// Whether the card is drawn.
    pub shown: bool,
    /// The card's title: "Schiller" for labradorite, "Play-of-Color" otherwise.
    pub title: &'static str,
    /// Whether the design's play-of-color is switched on.
    pub on: bool,
}

/// The card's shown, title and switch state for `design`'s own material, as the shared rule
/// (`pleochroma_web_core::stone_tab::structure_card_state`) reports it: `shown` covers a
/// built-in or selected material with a structure; a custom material's own structure shows the
/// card through `structure_card`'s `own_structure`.
fn card_state(design: &Design) -> CardState {
    let state = structure_card_state(design);
    CardState {
        shown: state.shown,
        title: state.title,
        on: state.on,
    }
}

/// Shows `controls` in the card's model.
fn write_controls(model: &StructureCardModel<'_>, controls: &StructureControls) {
    model.set_on(controls.on);
    model.set_pattern(controls.pattern);
    model.set_size_set(!controls.size_auto);
    model.set_size(controls.size);
    model.set_low_nm(controls.low_nm);
    model.set_high_nm(controls.high_nm);
    model.set_purity(controls.purity);
    model.set_coverage(controls.coverage);
    model.set_seed(controls.seed.as_str().into());
}

/// The controls as the card's model holds them.
fn read_controls(model: &StructureCardModel<'_>) -> StructureControls {
    StructureControls {
        on: model.get_on(),
        pattern: model.get_pattern(),
        size_auto: !model.get_size_set(),
        size: model.get_size(),
        low_nm: model.get_low_nm(),
        high_nm: model.get_high_nm(),
        purity: model.get_purity(),
        coverage: model.get_coverage(),
        seed: model.get_seed().to_string(),
    }
}

/// Shows the pattern pills' labels in the card, leaving the model alone when the labels are
/// already what it shows (so a refresh per slider tick does not rebuild the pills).
fn set_pattern_labels(model: &StructureCardModel<'_>, labels: &[&'static str]) {
    let shown: Vec<String> = model
        .get_pattern_labels()
        .iter()
        .map(|label| label.to_string())
        .collect();
    if shown.iter().map(String::as_str).eq(labels.iter().copied()) {
        return;
    }
    let labels: Vec<SharedString> = labels
        .iter()
        .map(|label| SharedString::from(*label))
        .collect();
    model.set_pattern_labels(ModelRc::new(VecModel::from(labels)));
}

/// Blanks `StructureCardModel`: no design is loaded. The card returns to folded.
pub(super) fn clear(ui: &AppWindow) {
    let model = ui.global::<StructureCardModel>();
    model.set_shown(false);
    model.set_title(SharedString::new());
    model.set_editable(false);
    model.set_controls_available(false);
    model.set_own_structure(false);
    model.set_own_text(SharedString::new());
    model.set_folded(true);
    write_controls(&model, &StructureControls::default());
    model.set_seed(SharedString::new());
    model.set_pattern_labels(ModelRc::default());
    STRUCTURE_GESTURE.set(SliderGesture::Idle);
}

/// One refresh of the Play-of-Color card (`StructureCardModel`).
pub(super) fn push(pcx: &PushCtx<'_>) {
    let state = card_state(pcx.design);
    let card = structure_card(pcx.design, pcx.custom);
    debug_assert_eq!(card.own_text, OWN_STRUCTURE_TEXT);
    debug_assert!(card.own_structure || state.on == card.controls.on);
    let model = pcx.ui.global::<StructureCardModel>();
    // The browser shows no view-only design on the Stone tab: an open design is editable.
    model.set_shown(state.shown || card.own_structure);
    model.set_title(state.title.into());
    model.set_editable(true);
    model.set_controls_available(card.controls_available);
    model.set_own_structure(card.own_structure);
    model.set_own_text(OWN_STRUCTURE_TEXT.into());
    write_controls(&model, &card.controls);
    set_pattern_labels(&model, &PATTERN_LABELS);
}

/// What one card edit did to the open design.
enum Commit {
    /// The design already holds those effects (no edit).
    Unchanged,
    /// The edit applied.
    Applied,
    /// The editor refused the edit with this message.
    Refused(String),
    /// A slider move of a gesture whose design is gone (no edit).
    Stale,
}

/// Applies `controls` to the open design's structure as one `Edit::SetRenderEffects`, coalesced
/// under the card's slider gesture when `slider` is set: a move of a gesture whose design is
/// gone applies nothing. `None` when no design is open.
fn commit(ctx: &Ctx, controls: &StructureControls, slider: bool) -> Option<Commit> {
    let mut borrowed = ctx.state.borrow_mut();
    let app = &mut *borrowed;
    let epoch = app.design_epoch;
    let design_state = app.design.as_mut()?;
    let session = &mut design_state.session;
    let moved = if slider {
        let mut state = STRUCTURE_GESTURE.get();
        let anchor = GestureAnchor::new(epoch, session.current_generation());
        let moved = state.moved(anchor, coalesce_now, ());
        STRUCTURE_GESTURE.set(state);
        let Some(moved) = moved else {
            return Some(Commit::Stale);
        };
        Some(moved)
    } else {
        None
    };
    let base = session.design.render_effects;
    let effects = shared::effects_from_controls(controls, base.structure.as_ref());
    let next = StoneRenderEffects {
        structure: effects,
        ..base
    };
    let Some(edit) = effects_edit(&session.design, next) else {
        return Some(Commit::Unchanged);
    };
    let result = match moved {
        Some(moved) => {
            if moved.first {
                session.end_coalesce_run();
            }
            let result = session.apply_coalescing(edit, STRUCTURE_SLIDER_KEY, moved.now);
            let mut state = STRUCTURE_GESTURE.get();
            state.applied(session.current_generation());
            STRUCTURE_GESTURE.set(state);
            result
        }
        None => session.apply(edit),
    };
    Some(match result {
        Ok(_) => Commit::Applied,
        Err(error) => Commit::Refused(error.to_string()),
    })
}

/// The Show switch, a pattern pill or Set Patch Size changed: one undo step. Switching the card
/// on starts from the material's own default choice (`structure_card::structure_edited`).
fn apply_controls_edited(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<StructureCardModel>();
    let now = read_controls(&model);
    let edited = {
        let app = ctx.state.borrow();
        let Some(design_state) = app.design.as_ref() else {
            return;
        };
        let design = &design_state.session.design;
        let before = shared::controls_for(design.render_effects.structure.as_ref());
        let material_name = stone_material(design, &app.custom_materials)
            .map_or_else(String::new, |material| material.name);
        shared::structure_edited(&before, now.clone(), &material_name)
    };
    if edited != now {
        write_controls(&model, &edited);
    }
    match commit(ctx, &edited, false) {
        Some(Commit::Applied) => finish_no_tier(ctx),
        Some(Commit::Refused(message)) => {
            show_message(ctx, MessageKind::Error, &message);
            refresh(ctx);
        }
        Some(Commit::Unchanged | Commit::Stale) | None => {}
    }
}

/// A card slider moved: the design's play-of-color follows every move, coalesced into one
/// undo step per gesture (`STRUCTURE_SLIDER_KEY`). A refusal forgets the gesture, shows its
/// message and puts the controls back on the design's values.
fn apply_slider(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let controls = read_controls(&ui.global::<StructureCardModel>());
    match commit(ctx, &controls, true) {
        Some(Commit::Applied) => finish_no_tier(ctx),
        Some(Commit::Refused(message)) => {
            STRUCTURE_GESTURE.set(SliderGesture::Idle);
            show_message(ctx, MessageKind::Error, &message);
            refresh(ctx);
        }
        Some(Commit::Stale) => refresh(ctx),
        Some(Commit::Unchanged) | None => {}
    }
}

/// A card slider was let go: ends the coalescing run of the gesture on its own design, and
/// puts the controls back when the gesture's design is gone.
fn release_slider(ctx: &Ctx) {
    let mut state = STRUCTURE_GESTURE.replace(SliderGesture::Idle);
    let released = {
        let mut app = ctx.state.borrow_mut();
        let epoch = app.design_epoch;
        app.design.as_mut().map(|design_state| {
            let session = &mut design_state.session;
            let released = state.released(GestureAnchor::new(epoch, session.current_generation()));
            if matches!(released, Release::Owned(())) {
                session.end_coalesce_run();
            }
            released
        })
    };
    if released == Some(Release::Stale) {
        refresh(ctx);
    }
}

/// Reseed: a new seed with every other value kept, as one undo step. Nothing changes while the
/// structure is switched off.
fn apply_reseed(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<StructureCardModel>();
    let mut controls = read_controls(&model);
    if !controls.on {
        return;
    }
    shared::reseed(&mut controls);
    write_controls(&model, &controls);
    match commit(ctx, &controls, false) {
        Some(Commit::Applied) => finish_no_tier(ctx),
        Some(Commit::Refused(message)) => {
            show_message(ctx, MessageKind::Error, &message);
            refresh(ctx);
        }
        Some(Commit::Unchanged | Commit::Stale) | None => {}
    }
}

/// Registers the Play-of-Color card's callbacks (`StructureCardModel`).
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<StructureCardModel>();
    let c = ctx.clone();
    model.on_structure_edited(move || apply_controls_edited(&c));
    let c = ctx.clone();
    model.on_structure_moved(move || apply_slider(&c));
    let c = ctx.clone();
    model.on_structure_released(move || release_slider(&c));
    let c = ctx.clone();
    model.on_structure_reseed(move || apply_reseed(&c));
    model.on_ray_traced_note(|title| shared::ray_traced_note(&title).into());
}
