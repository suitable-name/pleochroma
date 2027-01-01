//! The Stone tab's Clarity card: the design's inclusions (`StoneRenderEffects::inclusions`)
//! under the Inclusion Haze row.
//!
//! Mirrors the desktop Stone tab's Inclusions group
//! (`apps/pleochroma-cut/ui/components/parameters_panel/inclusions_section.slint`, with
//! `physics_effects_ui.rs` in `apps/pleochroma-cut`): the preset rows, Density, Set Silk Turn,
//! Silk Turn, Sheen, Silk Color and Show Silk Directions show and edit the shared rules in
//! `pleochroma_editor::inclusions`, so the browser offers the same presets, the same blocked
//! rows and the same notes as the desktop. A preset click calls `inclusions::choose_preset`:
//! a blocked preset changes nothing, and an applied choice is one undoable
//! `Edit::SetRenderEffects` (an unchanged choice writes no history entry, the shared
//! `stone_look::effects_edit` rule) ending in `finish_no_tier`. Set Silk Turn, Sheen and Silk
//! Color are one edit each through `inclusions::with_controls`; the Density and Silk Turn
//! sliders write every move into the design and coalesce the gesture on the page clock into
//! one undo step (`CLARITY_DENSITY_KEY`, `CLARITY_TURN_KEY`); a gesture belongs to the design
//! it started on (`pleochroma_web_core::slider_gesture`). Show Silk Directions is a
//! session-only view aid: it sets `WebApp::show_silk_directions` and refreshes the Crystal
//! Axis overlay, which draws the silk directions (`views::axis_overlay`), and is never saved.
//! The desktop raises no lesson event here and the silk goals read the design, so nothing
//! here raises one.
//!
//! The card's data comes from `pleochroma_web_core::stone_tab::clarity_card` (the shared
//! rules over the material the design traces); `ray-traced` is the render engine
//! (`RenderSettings::engine == 1`), under which the card says that inclusions are not drawn.
//! Nothing here reads a clock of its own (the time comes from the page), a file or a thread,
//! so it runs the same on wasm32.

use crate::{
    AppWindow, ClarityModel,
    app::{
        Ctx, coalesce_now,
        push::{MessageKind, show_message},
    },
    editor::inspector::{PushCtx, finish_no_tier, refresh},
    views::axis_overlay,
};
use pleochroma_cut_core::StoneRenderEffects;
use pleochroma_editor::{
    inclusions::{self, InclusionControls},
    manipulate::GestureAnchor,
    stone_look::effects_edit,
};
use pleochroma_web_core::{
    slider_gesture::{Release, SliderGesture},
    stone_tab::{clarity_card, stone_material},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{cell::Cell, thread::LocalKey};

/// The coalescing key of one Density slider gesture: distinct from [`CLARITY_TURN_KEY`], the
/// look sliders' keys, the crystal-axis angle keys, the structure card's key and the drag and
/// nudge keys.
pub const CLARITY_DENSITY_KEY: u64 = 0x5354_4C4B_0000_0006;
/// The coalescing key of one Silk Turn slider gesture.
pub const CLARITY_TURN_KEY: u64 = 0x5354_4C4B_0000_0007;

/// One card slider's gesture.
type CardGesture = &'static LocalKey<Cell<SliderGesture<()>>>;

thread_local! {
    /// The Density slider gesture.
    static DENSITY_GESTURE: Cell<SliderGesture<()>> = const { Cell::new(SliderGesture::Idle) };
    /// The Silk Turn slider gesture.
    static TURN_GESTURE: Cell<SliderGesture<()>> = const { Cell::new(SliderGesture::Idle) };
}

/// One Inclusions edit rule: the design's effects and the name of the material it traces
/// ("" when nothing resolves) give the new effects, or `None` when the choice is refused (a
/// preset blocked by a missing Second Axis).
type EditRule<'a> = Box<dyn FnOnce(&StoneRenderEffects, &str) -> Option<StoneRenderEffects> + 'a>;

/// What one card edit did to the open design.
enum Commit {
    /// The design already holds those effects, or the choice is blocked (no edit).
    Unchanged,
    /// The edit applied.
    Applied,
    /// The editor refused the edit with this message.
    Refused(String),
    /// A slider move of a gesture whose design is gone (no edit).
    Stale,
}

/// Shows the preset rows in the card, leaving the model alone when the names and their
/// blocked flags are already what it shows (so a refresh per slider tick does not rebuild the
/// buttons).
fn set_rows(model: &ClarityModel<'_>, rows: &[(&'static str, bool)]) {
    let names: Vec<SharedString> = model.get_names().iter().collect();
    let blocked: Vec<bool> = model.get_blocked().iter().collect();
    let unchanged = names.len() == rows.len()
        && names
            .iter()
            .zip(rows)
            .all(|(name, (row, _))| name.as_str() == *row)
        && blocked
            .iter()
            .zip(rows)
            .all(|(shown, (_, hidden))| *shown == *hidden);
    if unchanged {
        return;
    }
    let names: Vec<SharedString> = rows
        .iter()
        .map(|(name, _)| SharedString::from(*name))
        .collect();
    let blocked: Vec<bool> = rows.iter().map(|(_, blocked)| *blocked).collect();
    model.set_names(ModelRc::new(VecModel::from(names)));
    model.set_blocked(ModelRc::new(VecModel::from(blocked)));
}

/// Blanks `ClarityModel`: no design is loaded. The gestures in progress are forgotten.
pub(super) fn clear(ui: &AppWindow) {
    let model = ui.global::<ClarityModel>();
    model.set_names(ModelRc::default());
    model.set_blocked(ModelRc::default());
    model.set_preset(SharedString::new());
    model.set_density(InclusionControls::default().density);
    model.set_turn_set(false);
    model.set_turn(0.0);
    model.set_sheen(0);
    model.set_silk_color(0);
    model.set_note(SharedString::new());
    model.set_own_count(0);
    model.set_own_text(SharedString::new());
    model.set_show_silk_directions(false);
    model.set_ray_traced(false);
    DENSITY_GESTURE.with(|cell| cell.set(SliderGesture::Idle));
    TURN_GESTURE.with(|cell| cell.set(SliderGesture::Idle));
}

/// One refresh of the Clarity card (`ClarityModel`) from the shared `clarity_card`.
pub(super) fn push(pcx: &PushCtx<'_>) {
    let card = clarity_card(pcx.design, pcx.custom);
    let model = pcx.ui.global::<ClarityModel>();
    set_rows(&model, &card.rows);
    model.set_preset(card.chosen.as_str().into());
    model.set_density(card.controls.density);
    model.set_turn_set(card.controls.turn_set);
    model.set_turn(card.controls.turn_deg);
    model.set_sheen(card.controls.sheen);
    model.set_silk_color(card.controls.color);
    model.set_note(card.note.into());
    model.set_own_count(i32::try_from(card.own_count).unwrap_or(i32::MAX));
    model.set_own_text(card.own_text.as_str().into());
    model.set_show_silk_directions(pcx.app.show_silk_directions);
    model.set_ray_traced(pcx.app.settings.engine == 1);
}

/// Applies `rule` to the open design's effects against the material it traces as one
/// `Edit::SetRenderEffects`, coalesced under `gesture` (key and slider slot) when it is `Some`:
/// a move of a gesture whose design is gone applies nothing. A rule that returns `None`
/// (a blocked preset) and effects the design already has change nothing (`effects_edit`).
/// `None` when no design is open.
fn commit(ctx: &Ctx, rule: EditRule<'_>, gesture: Option<(u64, CardGesture)>) -> Option<Commit> {
    let mut borrowed = ctx.state.borrow_mut();
    let app = &mut *borrowed;
    let custom = &app.custom_materials;
    let epoch = app.design_epoch;
    let design_state = app.design.as_mut()?;
    let session = &mut design_state.session;
    let moved = match gesture {
        Some((key, slot)) => {
            let mut state = slot.with(Cell::get);
            let anchor = GestureAnchor::new(epoch, session.current_generation());
            let moved = state.moved(anchor, coalesce_now, ());
            slot.with(|cell| cell.set(state));
            let Some(moved) = moved else {
                return Some(Commit::Stale);
            };
            Some((key, slot, moved))
        }
        None => None,
    };
    let material_name =
        stone_material(&session.design, custom).map_or_else(String::new, |material| material.name);
    let Some(next) = rule(&session.design.render_effects, &material_name) else {
        return Some(Commit::Unchanged);
    };
    let Some(edit) = effects_edit(&session.design, next) else {
        return Some(Commit::Unchanged);
    };
    let result = match moved {
        Some((key, slot, moved)) => {
            if moved.first {
                session.end_coalesce_run();
            }
            let result = session.apply_coalescing(edit, key, moved.now);
            let mut state = slot.with(Cell::get);
            state.applied(session.current_generation());
            slot.with(|cell| cell.set(state));
            result
        }
        None => session.apply(edit),
    };
    Some(match result {
        Ok(_) => Commit::Applied,
        Err(error) => Commit::Refused(error.to_string()),
    })
}

/// Applies one Inclusions click (`rule`) as one undo step and re-pushes the tab. A refusal
/// shows its message and puts the controls back on the design's values.
fn apply(ctx: &Ctx, rule: EditRule<'_>) {
    match commit(ctx, rule, None) {
        Some(Commit::Applied) => finish_no_tier(ctx),
        Some(Commit::Refused(message)) => {
            show_message(ctx, MessageKind::Error, &message);
            refresh(ctx);
        }
        Some(Commit::Unchanged | Commit::Stale) | None => {}
    }
}

/// One move of a slider gesture: the edit is coalesced under the gesture's key and clock
/// reading. A refusal forgets the gesture, shows its message and puts the controls back on the
/// design's values; so does a move over another design than the gesture's.
fn apply_move(ctx: &Ctx, gesture: CardGesture, key: u64, rule: EditRule<'_>) {
    match commit(ctx, rule, Some((key, gesture))) {
        Some(Commit::Applied) => finish_no_tier(ctx),
        Some(Commit::Refused(message)) => {
            gesture.with(|cell| cell.set(SliderGesture::Idle));
            show_message(ctx, MessageKind::Error, &message);
            refresh(ctx);
        }
        Some(Commit::Stale) => refresh(ctx),
        Some(Commit::Unchanged) | None => {}
    }
}

/// A card slider was let go: ends the coalescing run of the gesture on its own design, and
/// puts the controls back when the gesture's design is gone.
fn release_slider(ctx: &Ctx, gesture: CardGesture) {
    let mut state = gesture.replace(SliderGesture::Idle);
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

/// `effects` with its inclusion controls changed by `change` (`inclusions::with_controls`).
fn edit_controls(
    effects: &StoneRenderEffects,
    change: impl FnOnce(&mut InclusionControls),
) -> StoneRenderEffects {
    let mut controls = inclusions::controls_for(effects.inclusions.as_ref());
    change(&mut controls);
    inclusions::with_controls(effects, &controls)
}

/// A preset row or "None" was clicked: `inclusions::choose_preset` gives the new effects, or
/// nothing when the preset is blocked for the material's missing Second Axis.
fn choose_preset(ctx: &Ctx, name: &str) {
    let name = name.to_owned();
    apply(
        ctx,
        Box::new(move |effects, material_name| {
            inclusions::choose_preset(effects, material_name, &name)
        }),
    );
}

/// The Density slider moved to `value` during a gesture: the design's density follows every
/// move, coalesced into one undo step per gesture (`CLARITY_DENSITY_KEY`).
fn density_moved(ctx: &Ctx, value: f32) {
    let density = if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    };
    apply_move(
        ctx,
        &DENSITY_GESTURE,
        CLARITY_DENSITY_KEY,
        Box::new(move |effects, _material_name| {
            Some(edit_controls(effects, |controls| {
                controls.density = density;
            }))
        }),
    );
}

/// Set Silk Turn toggled: whether the Silk Turn is set about the crystal axis, as one undo
/// step. Switching it on starts at the stored turn (zero when none is stored).
fn turn_set_toggled(ctx: &Ctx, on: bool) {
    apply(
        ctx,
        Box::new(move |effects, _material_name| {
            Some(edit_controls(effects, |controls| controls.turn_set = on))
        }),
    );
}

/// The Silk Turn slider moved to `value` degrees during a gesture: the design's turn follows
/// every move, coalesced into one undo step per gesture (`CLARITY_TURN_KEY`).
fn turn_moved(ctx: &Ctx, value: f32) {
    let turn = if value.is_finite() {
        value.clamp(0.0, 180.0)
    } else {
        0.0
    };
    apply_move(
        ctx,
        &TURN_GESTURE,
        CLARITY_TURN_KEY,
        Box::new(move |effects, _material_name| {
            Some(edit_controls(effects, |controls| {
                controls.turn_set = true;
                controls.turn_deg = turn;
            }))
        }),
    );
}

/// A Sheen pill was chosen: the design's sheen choice, as one undo step.
fn sheen_chosen(ctx: &Ctx, index: i32) {
    apply(
        ctx,
        Box::new(move |effects, _material_name| {
            Some(edit_controls(effects, |controls| controls.sheen = index))
        }),
    );
}

/// A Silk Color pill was chosen: the design's silk color choice, as one undo step.
fn silk_color_chosen(ctx: &Ctx, index: i32) {
    apply(
        ctx,
        Box::new(move |effects, _material_name| {
            Some(edit_controls(effects, |controls| controls.color = index))
        }),
    );
}

/// Show Silk Directions toggled: the session-only flag the Crystal Axis overlay reads. Turning
/// the lines on turns that overlay on for the session (not saved); turning them off recomputes
/// it without them.
fn show_silk_toggled(ctx: &Ctx, show: bool) {
    ctx.state.borrow_mut().show_silk_directions = show;
    if show {
        axis_overlay::show_for_session(ctx);
    } else {
        axis_overlay::refresh(ctx);
    }
}

/// Registers the Clarity card's callbacks (`ClarityModel`).
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<ClarityModel>();
    let c = ctx.clone();
    model.on_preset_chosen(move |name| choose_preset(&c, name.as_str()));
    let c = ctx.clone();
    model.on_density_moved(move |value| density_moved(&c, value));
    let c = ctx.clone();
    model.on_density_released(move || release_slider(&c, &DENSITY_GESTURE));
    let c = ctx.clone();
    model.on_turn_set_toggled(move |on| turn_set_toggled(&c, on));
    let c = ctx.clone();
    model.on_turn_moved(move |value| turn_moved(&c, value));
    let c = ctx.clone();
    model.on_turn_released(move || release_slider(&c, &TURN_GESTURE));
    let c = ctx.clone();
    model.on_sheen_chosen(move |index| sheen_chosen(&c, index));
    let c = ctx.clone();
    model.on_silk_color_chosen(move |index| silk_color_chosen(&c, index));
    let c = ctx.clone();
    model.on_show_silk_toggled(move |show| show_silk_toggled(&c, show));
}
