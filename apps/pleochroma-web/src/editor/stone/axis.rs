//! The Stone tab's Crystal Axis card: the design's crystal axis direction, its presets, the
//! "Set for This Stone" sliders and the Second Axis of a biaxial stone.
//!
//! Mirrors the desktop Stone tab's Crystal Axis section
//! (`apps/pleochroma-cut/ui/components/settings_dialog/crystal_axis_section.slint`, with
//! `gui/render/crystal_axis_ui.rs` in `apps/pleochroma-cut`): every value and every edit is
//! the shared rule in `pleochroma_editor::crystal_axis`, so the browser applies the same
//! angles, the same presets and the same refusals as the desktop and the phone. Each click
//! applies one undoable `Edit::SetRenderEffects` and raises the lesson event the desktop
//! raises for it (the preset events come from `geometry_preset_event` and
//! `color_preset_event`); a Tilt, Azimuth or Second Axis Turn slider gesture writes every move
//! into the design and coalesces the gesture on the page clock into one undo step
//! (`STONE_ANGLES_KEY`, `STONE_TURN_KEY`), the turn slider raising
//! `CRYSTAL_SECOND_AXIS_CHANGED` once when it is let go. A gesture belongs to the design it
//! started on (`pleochroma_web_core::slider_gesture`): after a design switch or an Undo its
//! moves and its release edit and announce nothing.
//!
//! The card's data comes from `pleochroma_web_core::stone_tab`: the shared section for the
//! material the linked render traces, the width direction of the solved stone (measured once
//! per design generation, `WidthCache`) and the material's color-named presets from the
//! page's memo (`WebApp::color_presets`, shared with the Rough Planner). The push, the
//! color-preset click's lesson event and the edit all ask that memo, so a slider tick or an
//! unrelated refresh never integrates the spectra again, and the model's color
//! lists are replaced only when they change, so it does not rebuild the preset buttons either.
//! A click that leaves the design's effects as they are applies no edit (the shared rule
//! `pleochroma_editor::stone_look::effects_edit` writes no history entry for an unchanged
//! control). The card is never behind Advanced.
//!
//! Nothing here reads a clock of its own (the time comes from the page), a file or a thread,
//! so it runs the same on wasm32.

use crate::{
    AppWindow, AxisCardModel,
    app::{
        Ctx, coalesce_now,
        push::{MessageKind, show_message},
        state::WebApp,
    },
    editor::{
        guide::raise,
        inspector::{PushCtx, finish_no_tier, refresh},
    },
    views::axis_overlay,
};
use pleochroma::{cast::f64_to_f32, optics::materials::GemMaterial};
use pleochroma_cut_core::{AxisPreset, StoneRenderEffects};
use pleochroma_editor::{
    crystal_axis::{self, AxisEditError, PresetChoice},
    guide::viewing_events::{
        CRYSTAL_AXIS_AS_MATERIAL, CRYSTAL_AXIS_SET_FOR_STONE, CRYSTAL_SECOND_AXIS_CHANGED,
        color_preset_event, geometry_preset_event,
    },
    manipulate::GestureAnchor,
    stone_look::effects_edit,
};
use pleochroma_web_core::{
    slider_gesture::{Move, Release, SliderGesture},
    stone_tab::{WidthCache, axis_card_with, stone_material},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    cell::{Cell, RefCell},
    thread::LocalKey,
};

/// The coalescing key of one Tilt or Azimuth slider gesture: distinct from
/// [`STONE_TURN_KEY`], the look sliders' keys and the drag and nudge keys.
pub const STONE_ANGLES_KEY: u64 = 0x5354_4C4B_0000_0003;
/// The coalescing key of one Second Axis Turn slider gesture.
pub const STONE_TURN_KEY: u64 = 0x5354_4C4B_0000_0004;

/// One card slider's gesture.
type CardGesture = &'static LocalKey<Cell<SliderGesture<()>>>;

thread_local! {
    /// The Tilt / Azimuth slider gesture.
    static ANGLES_GESTURE: Cell<SliderGesture<()>> = const { Cell::new(SliderGesture::Idle) };
    /// The Second Axis Turn slider gesture.
    static TURN_GESTURE: Cell<SliderGesture<()>> = const { Cell::new(SliderGesture::Idle) };
    /// The measured width direction of the open design's solved stone, remembered per design
    /// generation. Slint callbacks run on the UI thread, so this lives in a `thread_local`.
    static WIDTH_CACHE: RefCell<WidthCache> = RefCell::new(WidthCache::default());
}

/// One Crystal Axis edit rule: the design's effects and the material it traces (`None` when
/// nothing resolves) give the new effects, or the editor's refusal.
type AxisRule<'a> = Box<
    dyn FnOnce(
            &StoneRenderEffects,
            Option<&GemMaterial>,
        ) -> Result<StoneRenderEffects, AxisEditError>
        + 'a,
>;

/// The width azimuth of the open design's solved stone, measured once per design generation
/// ([`WidthCache`]); `None` while the design is unsolved.
fn width_azimuth_of(app: &WebApp) -> Option<f64> {
    let design_state = app.design.as_ref()?;
    let generation = design_state.session.current_generation();
    WIDTH_CACHE.with(|cache| {
        cache.borrow_mut().width_azimuth(
            generation,
            &design_state.session.design,
            app.current_solved(),
        )
    })
}

/// `labels` as a Slint string-list model.
fn strings(labels: &[&'static str]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        labels
            .iter()
            .map(|label| SharedString::from(*label))
            .collect::<Vec<_>>(),
    ))
}

/// Shows the material's color-named presets in the card, leaving the model alone when the
/// names are already what it shows (so a refresh per slider tick does not rebuild the buttons).
fn set_color_presets(model: &AxisCardModel<'_>, labels: &[&'static str], swatches: &[[u8; 3]]) {
    let shown: Vec<String> = model
        .get_color_labels()
        .iter()
        .map(|name| name.to_string())
        .collect();
    if shown.iter().map(String::as_str).eq(labels.iter().copied()) {
        return;
    }
    model.set_color_labels(strings(labels));
    let colors: Vec<slint::Color> = swatches
        .iter()
        .map(|&[r, g, b]| slint::Color::from_rgb_u8(r, g, b))
        .collect();
    model.set_color_swatches(ModelRc::new(VecModel::from(colors)));
}

/// Blanks `AxisCardModel`: no design is loaded. The card returns to folded.
pub(super) fn clear(ui: &AppWindow) {
    let model = ui.global::<AxisCardModel>();
    model.set_material_name(SharedString::new());
    model.set_axis_available(false);
    model.set_biaxial(false);
    model.set_biaxial_text(SharedString::new());
    model.set_set_for_stone(false);
    model.set_tilt(0.0);
    model.set_azimuth(0.0);
    model.set_second_set(false);
    model.set_second_turn(0.0);
    model.set_geometry_labels(ModelRc::default());
    model.set_geometry_hints(ModelRc::default());
    model.set_width_available(false);
    model.set_color_labels(ModelRc::default());
    model.set_color_swatches(ModelRc::default());
    model.set_active_preset(-1);
    model.set_note(SharedString::new());
    model.set_linked(true);
    model.set_axis_folded(true);
    ANGLES_GESTURE.with(|cell| cell.set(SliderGesture::Idle));
    TURN_GESTURE.with(|cell| cell.set(SliderGesture::Idle));
}

/// One refresh of the Crystal Axis card (`AxisCardModel`) from the shared `axis_card_with`.
pub(super) fn push(pcx: &PushCtx<'_>) {
    let generation = pcx.design_state.session.current_generation();
    let width_azimuth = WIDTH_CACHE.with(|cache| {
        cache
            .borrow_mut()
            .width_azimuth(generation, pcx.design, pcx.solved)
    });
    let card = axis_card_with(
        pcx.design,
        pcx.custom,
        width_azimuth,
        &pcx.app.color_presets,
    );
    let section = &card.section;
    let model = pcx.ui.global::<AxisCardModel>();
    model.set_material_name(card.material_name.into());
    model.set_axis_available(section.offers.available);
    model.set_biaxial(section.offers.biaxial);
    model.set_biaxial_text(section.biaxial_text.as_str().into());
    model.set_set_for_stone(section.set_for_stone);
    model.set_tilt(f64_to_f32(section.tilt_deg));
    model.set_azimuth(f64_to_f32(section.azimuth_deg));
    model.set_second_set(section.second.is_some());
    model.set_second_turn(f64_to_f32(section.second.unwrap_or(0.0)));
    model.set_geometry_labels(strings(&card.geometry_labels));
    model.set_geometry_hints(strings(&card.geometry_hints));
    model.set_width_available(section.offers.width_preset_available);
    set_color_presets(&model, &card.color_labels, &card.color_swatches);
    model.set_active_preset(section.active.map_or(-1, PresetChoice::model_index));
    model.set_note(section.note.into());
    model.set_linked(pcx.app.settings.link_material);
}

/// What one card edit did to the open design.
enum Commit {
    /// The effects are on the design (an unchanged control included).
    Done,
    /// A slider move of a gesture whose design is gone (no edit).
    Stale,
    /// The rule or the editor refused with this message.
    Refused(String),
}

/// Runs `rule` on the open design's effects against the material it traces and applies the
/// new effects as one `Edit::SetRenderEffects`, coalesced under `gesture` (key and slider
/// slot) when it is `Some`: a move of a gesture whose design is gone applies nothing. Effects
/// the design already has apply no edit (`pleochroma_editor::stone_look::effects_edit`). `None`
/// when no design is open.
fn commit(ctx: &Ctx, rule: AxisRule<'_>, gesture: Option<(u64, CardGesture)>) -> Option<Commit> {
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
    let material = stone_material(&session.design, custom);
    let effects = match rule(&session.design.render_effects, material.as_ref()) {
        Ok(effects) => effects,
        Err(error) => return Some(Commit::Refused(error.message().to_owned())),
    };
    // An unchanged control writes no history entry.
    let Some(edit) = effects_edit(&session.design, effects) else {
        return Some(Commit::Done);
    };
    let outcome = match moved {
        Some((key, slot, Move { now, first })) => {
            if first {
                session.end_coalesce_run();
            }
            let outcome = session.apply_coalescing(edit, key, now);
            let mut state = slot.with(Cell::get);
            state.applied(session.current_generation());
            slot.with(|cell| cell.set(state));
            outcome
        }
        None => session.apply(edit),
    };
    Some(match outcome {
        Ok(_) => Commit::Done,
        Err(error) => Commit::Refused(error.to_string()),
    })
}

/// Applies one Crystal Axis click: `rule` gives the new effects, the edit ends in
/// `finish_no_tier`, `event` is raised when there is one, and the axis overlay shows for the
/// session. A refusal shows its message and leaves the design unchanged.
fn apply(ctx: &Ctx, rule: AxisRule<'_>, event: Option<&'static str>) {
    match commit(ctx, rule, None) {
        Some(Commit::Done) => {
            finish_no_tier(ctx);
            if let Some(event) = event {
                raise(ctx, event);
            }
            axis_overlay::show_for_session(ctx);
        }
        Some(Commit::Refused(message)) => show_message(ctx, MessageKind::Error, &message),
        Some(Commit::Stale) | None => {}
    }
}

/// One move of a slider gesture: the edit is coalesced under the gesture's key and clock
/// reading. A refusal forgets the gesture, shows its message and puts the controls back on the
/// design's values; so does a move over another design than the gesture's.
fn apply_move(ctx: &Ctx, gesture: CardGesture, key: u64, rule: AxisRule<'_>) {
    match commit(ctx, rule, Some((key, gesture))) {
        Some(Commit::Done) => finish_no_tier(ctx),
        Some(Commit::Refused(message)) => {
            gesture.with(|cell| cell.set(SliderGesture::Idle));
            show_message(ctx, MessageKind::Error, &message);
            refresh(ctx);
        }
        Some(Commit::Stale) => refresh(ctx),
        None => {}
    }
}

/// A card slider was let go: ends the coalescing run of the gesture on its own design and
/// returns whether there was one to end; a gesture whose design is gone only puts the
/// controls back.
fn end_gesture(ctx: &Ctx, gesture: CardGesture) -> bool {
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
    released == Some(Release::Owned(()))
}

/// "Set for This Stone" or "As Material": one undoable edit, then the lesson event.
fn set_for_stone_chosen(ctx: &Ctx, chosen: bool) {
    if chosen {
        apply(
            ctx,
            Box::new(|effects, material| {
                let Some(material) = material else {
                    return Err(AxisEditError::NoAxis);
                };
                crystal_axis::set_for_this_stone(effects, material)
            }),
            Some(CRYSTAL_AXIS_SET_FOR_STONE),
        );
    } else {
        apply(
            ctx,
            Box::new(|effects, _material| Ok(crystal_axis::as_material(effects))),
            Some(CRYSTAL_AXIS_AS_MATERIAL),
        );
    }
}

/// A geometry preset button: sets the axis angles (the Second Axis is left alone) and raises
/// the preset's lesson event.
fn choose_geometry_preset(ctx: &Ctx, index: i32) {
    let Some(preset) = usize::try_from(index)
        .ok()
        .and_then(|index| AxisPreset::ALL.get(index).copied())
    else {
        return;
    };
    let width = width_azimuth_of(&ctx.state.borrow());
    apply(
        ctx,
        Box::new(move |effects, material| {
            let Some(material) = material else {
                return Err(AxisEditError::NoAxis);
            };
            crystal_axis::with_geometry_preset(effects, material, preset, width)
        }),
        Some(geometry_preset_event(preset)),
    );
}

/// The Color Pattern card's "Lay Axis in Table Plane": the shared
/// `pleochroma_editor::color_pattern::stone::lay_axis_in_table_plane` rule as one undoable
/// edit, raising the In the Table Plane preset's lesson event.
pub(super) fn lay_axis_in_table_plane(ctx: &Ctx) {
    apply(
        ctx,
        Box::new(|effects, material| {
            let Some(material) = material else {
                return Err(AxisEditError::NoAxis);
            };
            pleochroma_editor::color_pattern::stone::lay_axis_in_table_plane(effects, material)
        }),
        Some(geometry_preset_event(AxisPreset::InTheTablePlane)),
    );
}

/// A color-named preset button: sets the Crystal Axis and the Second Axis together and raises
/// the preset's lesson event.
fn choose_color_preset(ctx: &Ctx, index: i32) {
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    let event = {
        let app = ctx.state.borrow();
        app.design.as_ref().and_then(|design_state| {
            let material = stone_material(&design_state.session.design, &app.custom_materials)?;
            let presets = app.color_presets.presets(&material);
            presets
                .get(index)
                .map(|preset| color_preset_event(preset.id))
        })
    };
    let memo = ctx.state.borrow().color_presets.clone();
    apply(
        ctx,
        Box::new(move |effects, material| {
            let Some(material) = material else {
                return Err(AxisEditError::NoAxis);
            };
            let presets = memo.presets(material);
            crystal_axis::with_color_preset_from(effects, material, &presets, index)
        }),
        event,
    );
}

/// The Tilt or Azimuth slider moved to `(tilt, azimuth)` during a gesture: the design's axis
/// follows every move and the whole gesture is one undo step (`STONE_ANGLES_KEY`).
fn move_angles(ctx: &Ctx, tilt: f32, azimuth: f32) {
    apply_move(
        ctx,
        &ANGLES_GESTURE,
        STONE_ANGLES_KEY,
        Box::new(move |effects, material| {
            let Some(material) = material else {
                return Err(AxisEditError::NoAxis);
            };
            crystal_axis::with_angles(effects, material, f64::from(tilt), f64::from(azimuth))
        }),
    );
}

/// The Tilt or Azimuth slider was let go: ends the coalescing run of the gesture and shows the
/// axis overlay for the session.
fn release_angles(ctx: &Ctx) {
    if end_gesture(ctx, &ANGLES_GESTURE) {
        axis_overlay::show_for_session(ctx);
    }
}

/// The Second Axis "Set" or "Not Set" pill: "Set" uses the design's stored turn (zero when
/// none is stored). One undo step, then `CRYSTAL_SECOND_AXIS_CHANGED`.
fn choose_second_axis(ctx: &Ctx, set: bool) {
    let turn = ctx.state.borrow().design.as_ref().map_or(0.0, |state| {
        state
            .session
            .design
            .render_effects
            .c_axis_second_azimuth_deg
            .unwrap_or(0.0)
    });
    apply(
        ctx,
        Box::new(move |effects, material| {
            let Some(material) = material else {
                return Err(AxisEditError::NoAxis);
            };
            crystal_axis::with_second_axis(effects, material, set.then_some(turn))
        }),
        Some(CRYSTAL_SECOND_AXIS_CHANGED),
    );
}

/// The Second Axis Turn slider moved to `degrees` during a gesture: the design's turn follows
/// every move, one undo step per gesture (`STONE_TURN_KEY`).
fn move_turn(ctx: &Ctx, degrees: f32) {
    let turn = if degrees.is_finite() {
        f64::from(degrees.clamp(0.0, 180.0))
    } else {
        0.0
    };
    apply_move(
        ctx,
        &TURN_GESTURE,
        STONE_TURN_KEY,
        Box::new(move |effects, material| {
            let Some(material) = material else {
                return Err(AxisEditError::NoAxis);
            };
            crystal_axis::with_second_axis(effects, material, Some(turn))
        }),
    );
}

/// The Second Axis Turn slider was let go: ends the coalescing run and raises the Second Axis
/// change once for the whole gesture.
fn release_turn(ctx: &Ctx) {
    if !end_gesture(ctx, &TURN_GESTURE) {
        return;
    }
    raise(ctx, CRYSTAL_SECOND_AXIS_CHANGED);
    axis_overlay::show_for_session(ctx);
}

/// Registers the Crystal Axis card's callbacks (`AxisCardModel`).
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<AxisCardModel>();
    let c = ctx.clone();
    model.on_set_for_stone_chosen(move |chosen| set_for_stone_chosen(&c, chosen));
    let c = ctx.clone();
    model.on_geometry_preset_chosen(move |index| choose_geometry_preset(&c, index));
    let c = ctx.clone();
    model.on_color_preset_chosen(move |index| choose_color_preset(&c, index));
    let c = ctx.clone();
    model.on_angles_moved(move |tilt, azimuth| move_angles(&c, tilt, azimuth));
    let c = ctx.clone();
    model.on_angles_released(move || release_angles(&c));
    let c = ctx.clone();
    model.on_second_axis_chosen(move |set| choose_second_axis(&c, set));
    let c = ctx.clone();
    model.on_second_turn_moved(move |degrees| move_turn(&c, degrees));
    let c = ctx.clone();
    model.on_second_turn_released(move || release_turn(&c));
}
