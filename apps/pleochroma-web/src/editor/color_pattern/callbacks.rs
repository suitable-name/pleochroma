//! The registration of every `ColorPatternModel` callback of the browser Color Pattern dialog:
//! each dialog callback is turned into the shared `PatternAction` it stands for and handed to
//! `super::act` (the port of the desktop `wiring.rs`, `actions.rs` and `gallery_actions.rs`
//! callback registration).

use crate::{ColorPatternModel, app::Ctx};
use pleochroma_editor::color_pattern::{
    layer_actions::{layer_action, reorder_action},
    presets::{DeletePlan, delete_plan, suggested_name},
    session::{PatternAction, PatternSession},
};
use slint::ComponentHandle;

use super::{picker, presets, push, rename, stage, with_open};

/// Converts a non-negative index from the dialog (`usize` in the shared rules).
fn index_of(value: i32) -> Option<usize> {
    usize::try_from(value).ok()
}

/// Turns a callback's index into the action only when it is a valid list index.
fn act_index(ctx: &Ctx, index: i32, action: impl FnOnce(usize) -> PatternAction) {
    if let Some(index) = index_of(index) {
        super::act(ctx, action(index));
    }
}

/// Registers the dialog's callbacks; the picker's own are registered by [`picker::wire`].
pub(super) fn wire(ui: &crate::AppWindow, ctx: &Ctx) {
    let model = ui.global::<ColorPatternModel>();
    push::present_constants(&model);
    wire_gallery(ctx, &model);
    wire_stage(ctx, &model);
    wire_layers(ctx, &model);
    wire_zone(ctx, &model);
    wire_buttons(ctx, &model);
    picker::wire(ctx, &model);
}

/// The "Start From" gallery, its tiles and the preset name field.
fn wire_gallery(ctx: &Ctx, model: &ColorPatternModel<'_>) {
    let c = ctx.clone();
    model.on_open_gallery(move || super::act(&c, PatternAction::OpenGallery));
    let c = ctx.clone();
    model.on_close_gallery(move || super::act(&c, PatternAction::CloseGallery));
    let c = ctx.clone();
    model.on_typical_picked(move |index| act_index(&c, index, PatternAction::TypicalPicked));
    let c = ctx.clone();
    model.on_template_picked(move |index| act_index(&c, index, PatternAction::TemplatePicked));
    let c = ctx.clone();
    model.on_preset_picked(move |index| act_index(&c, index, PatternAction::PresetPicked));
    let c = ctx.clone();
    model.on_preset_delete(move |key| preset_delete(&c, key.as_str()));
    let c = ctx.clone();
    model.on_preset_delete_confirmed(move || preset_delete_confirmed(&c));
    let c = ctx.clone();
    model.on_preset_delete_cancelled(move || {
        let _ = with_open(|open| open.session.clear_delete_prompt());
        push::present(&c);
    });
    let c = ctx.clone();
    model.on_save_preset(move || save_preset(&c));
    let c = ctx.clone();
    model.on_preset_name_committed(move |name| preset_name_committed(&c, name.as_str()));
    let c = ctx.clone();
    model.on_preset_name_cancelled(move || super::act(&c, PatternAction::PresetNameCancelled));
    let c = ctx.clone();
    model.on_preset_name_edited(move || {
        let _ = with_open(|open| open.session.preset_name_edited());
        push::present(&c);
    });
}

/// The stage: the view switch, the inset, the slice rail and the Slice pointer.
fn wire_stage(ctx: &Ctx, model: &ColorPatternModel<'_>) {
    let c = ctx.clone();
    model.on_view_changed(move |view| {
        let _ = with_open(|open| open.hover = None);
        super::act(&c, PatternAction::ViewChanged(view));
    });
    let c = ctx.clone();
    model.on_swap_views(move || {
        let _ = with_open(|open| open.hover = None);
        super::act(&c, PatternAction::SwapViews);
    });
    let c = ctx.clone();
    model.on_slice_changed(move |position| {
        super::act(&c, PatternAction::SliceChanged(f64::from(position)));
    });
    let c = ctx.clone();
    model.on_viewport_pointer(move |fx, fy, kind| {
        if let Some(ui) = c.ui.upgrade() {
            stage::pointer(&c, fx, fy, kind, &ui);
        }
    });
}

/// Settles the open rename, then applies the action `of` finds in the session; nothing when it
/// finds none.
fn act_on_layer(ctx: &Ctx, of: impl FnOnce(&PatternSession) -> Option<PatternAction>) {
    rename::settle(ctx);
    if let Some(action) = with_open(|open| of(&open.session)).flatten() {
        super::act(ctx, action);
    }
}

/// The ... button of layer `id`: opens its menu, or closes it when it is open.
fn open_menu(ctx: &Ctx, id: i32) {
    rename::settle(ctx);
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<ColorPatternModel>();
    let next = if model.get_menu_id() == id { -1 } else { id };
    model.set_menu_id(next);
    push::present(ctx);
}

/// The layer list and the card actions.
fn wire_layers(ctx: &Ctx, model: &ColorPatternModel<'_>) {
    let c = ctx.clone();
    model.on_select_layer(move |id| {
        act_on_layer(&c, |session| {
            layer_action(session, id, PatternAction::SelectRow)
        });
    });
    let c = ctx.clone();
    model.on_add_zone(move |index| act_index(&c, index, PatternAction::AddZone));
    let c = ctx.clone();
    model.on_duplicate_layer(move |id| {
        act_on_layer(&c, |session| {
            layer_action(session, id, PatternAction::DuplicateRow)
        });
    });
    let c = ctx.clone();
    model.on_delete_layer(move |id| {
        act_on_layer(&c, |session| {
            layer_action(session, id, PatternAction::DeleteRow)
        });
    });
    let c = ctx.clone();
    model.on_move_layer(move |id, delta| {
        act_on_layer(&c, |session| {
            layer_action(session, id, |row| PatternAction::MoveRow(row, delta))
        });
    });
    let c = ctx.clone();
    model.on_reorder_layer(move |id, to| {
        act_on_layer(&c, |session| reorder_action(session, id, to));
    });
    let c = ctx.clone();
    model.on_toggle_layer(move |id| {
        act_on_layer(&c, |session| {
            layer_action(session, id, PatternAction::ToggleHidden)
        });
    });
    let c = ctx.clone();
    model.on_start_rename(move |id| rename::start(&c, id));
    let c = ctx.clone();
    model.on_commit_rename(move || rename::settle(&c));
    let c = ctx.clone();
    model.on_cancel_rename(move || rename::cancel(&c));
    let c = ctx.clone();
    model.on_open_menu(move |id| open_menu(&c, id));
}

/// The selected card's shape, parameters, size, colors and the pattern-wide settings.
fn wire_zone(ctx: &Ctx, model: &ColorPatternModel<'_>) {
    let c = ctx.clone();
    model.on_shape_changed(move |index| act_index(&c, index, PatternAction::ShapeChanged));
    let c = ctx.clone();
    model.on_param_changed(move |row, value| {
        if let Some(row) = index_of(row) {
            super::act(&c, PatternAction::ParamChanged(row, f64::from(value)));
        }
    });
    let c = ctx.clone();
    model.on_size_changed(move |value| {
        super::act(&c, PatternAction::SizeChanged(f64::from(value)));
    });
    let c = ctx.clone();
    model.on_variant_picked(move |index| act_index(&c, index, PatternAction::VariantPicked));
    let c = ctx.clone();
    model.on_convert_legacy(move || super::act(&c, PatternAction::ConvertLegacy));
    let c = ctx.clone();
    model.on_axis_changed(move |index| super::act(&c, PatternAction::AxisChanged(index)));
    let c = ctx.clone();
    model.on_tilt_turn_changed(move |tilt, turn| {
        super::act(
            &c,
            PatternAction::TiltTurnChanged(f64::from(tilt), f64::from(turn)),
        );
    });
    let c = ctx.clone();
    model.on_scale_mode_changed(move |relative| {
        super::act(&c, PatternAction::ScaleModeChanged(relative));
    });
    let c = ctx.clone();
    model.on_softness_changed(move |value| {
        super::act(&c, PatternAction::SoftnessChanged(f64::from(value)));
    });
}

/// Undo, redo, cancel, the discard bar and Save.
fn wire_buttons(ctx: &Ctx, model: &ColorPatternModel<'_>) {
    let c = ctx.clone();
    model.on_undo(move || super::act(&c, PatternAction::Undo));
    let c = ctx.clone();
    model.on_redo(move || super::act(&c, PatternAction::Redo));
    let c = ctx.clone();
    model.on_cancel(move || cancel(&c));
    let c = ctx.clone();
    model.on_discard_confirmed(move || super::act(&c, PatternAction::DiscardConfirmed));
    let c = ctx.clone();
    model.on_discard_declined(move || super::act(&c, PatternAction::DiscardDeclined));
    let c = ctx.clone();
    model.on_save(move || super::act(&c, PatternAction::Save));
    // Worker deliveries arrive on the UI thread through `spawn_local`; the callback exists for
    // the desktop window's inbox.
    model.on_drain_inbox(|| {});
}

/// Cancel closes the picker first; the session's Cancel then closes the gallery, asks before
/// discarding edits, or closes the dialog.
fn cancel(ctx: &Ctx) {
    rename::settle(ctx);
    if with_open(|open| open.picker.take().is_some()) == Some(true) {
        push::present(ctx);
        return;
    }
    super::act(ctx, PatternAction::Cancel);
}

/// The × of a preset tile, addressed by the preset's stored name: a saved preset and a damaged
/// one ask first, a newer one is only explained.
fn preset_delete(ctx: &Ctx, key: &str) {
    let plan = with_open(|open| delete_plan(&open.saved_presets, &open.unreadable_presets, key));
    match plan {
        Some(DeletePlan::Missing) | None => {}
        Some(DeletePlan::BuiltIn) => crate::app::push::show_message(
            ctx,
            crate::app::push::MessageKind::Warning,
            "A built-in preset cannot be deleted.",
        ),
        Some(DeletePlan::Confirm(prompt) | DeletePlan::Refused(prompt)) => {
            let _ = with_open(|open| open.session.set_delete_prompt(prompt));
            push::present(ctx);
        }
    }
}

/// The delete bar's Delete: removes the preset it named.
fn preset_delete_confirmed(ctx: &Ctx) {
    let name = with_open(|open| {
        let name = open
            .session
            .delete_prompt()
            .filter(|prompt| prompt.can_delete)
            .map(|prompt| prompt.name.clone());
        open.session.clear_delete_prompt();
        name
    })
    .flatten();
    if let Some(name) = name {
        presets::delete(ctx, &name);
    } else {
        push::present(ctx);
    }
}

/// "Save Current...": opens the name field with a suggestion.
fn save_preset(ctx: &Ctx) {
    rename::settle(ctx);
    let suggestion = with_open(|open| suggested_name(open.session.pattern(), &open.saved_presets));
    super::act(ctx, PatternAction::SavePreset);
    if let (Some(name), Some(ui)) = (suggestion, ctx.ui.upgrade()) {
        ui.global::<ColorPatternModel>()
            .set_preset_name(name.into());
    }
}

/// The name field's Save (or Enter): the session checks the name; an accepted name is written
/// to the preset store.
fn preset_name_committed(ctx: &Ctx, name: &str) {
    let trimmed = name.trim();
    super::act(ctx, PatternAction::PresetNameCommitted(trimmed.to_owned()));
    let accepted = with_open(|open| {
        if open.session.naming_preset() {
            None
        } else {
            Some(open.session.pattern().clone())
        }
    })
    .flatten();
    if let Some(pattern) = accepted {
        presets::save(ctx, trimmed, &pattern);
    }
}
