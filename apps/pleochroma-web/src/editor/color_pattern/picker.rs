//! The dialog's color picker: an `LCh` plane (chroma to the right, lightness up) at the current
//! hue, a hue strip, number fields for L, C and H, a hex field, the material's variants as chips,
//! and the color as it comes out in the stone. The port of the desktop
//! `apps/pleochroma-cut/src/gui/color_pattern/picker.rs`.
//!
//! The picker edits one color tile of the selected layer. Every change redraws the values at
//! once; the color in the stone needs a solve through `colors::submit_picker`, which starts
//! about [`DEBOUNCE`] after the last change, so a drag on the plane stays smooth. A solved color
//! goes into the session's cache, so "Use Color" stores it already solved.

use std::time::Duration;

use crate::{ColorPatternModel, PatternVariantChip, app::Ctx};
use pleochroma_cut_core::material::pattern::{PatternColor, ZoneColor};
use pleochroma_editor::color_pattern::{
    colors::{SwatchStone, cache_key, color_swatch, lch_of_rows, lch_to_rgb, zone_swatch},
    form::{SwatchPart, picker_title, slot_for, tile_specs},
    lch::{PLANE_MAX_CHROMA, delta_e, hue_strip, in_srgb_gamut, picker_plane, rgb_to_lch},
    model::f32_of,
    picker_draft::{Committed, PickerDrafts, PickerField, clamped, hex_of},
    session::PatternAction,
};
use slint::{Color, ComponentHandle, ModelRc, TimerMode, VecModel};

use super::{Open, colors, push, rename, with_open};

/// How long the solve waits after the last change of the picked color.
const DEBOUNCE: Duration = Duration::from_millis(150);
/// The plane's picture size in pixels.
const PLANE_SIZE: (usize, usize) = (280, 150);
/// The hue strip's picture size in pixels.
const STRIP_SIZE: (usize, usize) = (280, 16);
/// The largest hue the strip reaches, so the end of the strip is not the start again.
const MAX_HUE: f64 = 359.99;

/// The open picker: which tile it edits and the color as picked.
#[derive(Debug, Clone)]
pub(super) struct PickerState {
    /// The zone it edits (a stored index).
    pub zone: usize,
    /// The tile it was opened for (`PatternColorTile.slot`).
    pub which: i32,
    /// The picked `[L*, C*, h]`.
    pub lch: [f64; 3],
    /// The zone holds a variant: using the color first turns it into a picked color.
    pub from_variant: bool,
    /// The solve for the picked color failed.
    pub failed: bool,
    /// The color in the stone last solved, and its distance from the picked color (CIE76).
    pub last: Option<([u8; 3], f64)>,
    /// The text of the L, C, H and hex fields that is not part of `lch` yet.
    pub drafts: PickerDrafts,
}

/// A swatch color as Slint paints it.
const fn paint(rgb: [u8; 3]) -> Color {
    Color::from_rgb_u8(rgb[0], rgb[1], rgb[2])
}

/// The stone the swatches are drawn for.
const fn swatch_stone(open: &Open) -> SwatchStone<'_> {
    SwatchStone {
        path_mm: open.path_mm,
        width_mm: open.stone_width_mm,
        host: Some(&open.host),
    }
}

/// The whole hue degree the plane is drawn for (the planes are cached per degree).
fn hue_degree(hue: f64) -> i32 {
    pleochroma::cast::f64_to_i32(hue.rem_euclid(360.0).round()) % 360
}

/// The swatch of a variant's direction that tile `which` of a zone holding `color` shows.
fn direction_rgb(open: &Open, color: &PatternColor, which: i32, variant: usize) -> Option<[u8; 3]> {
    let variant = open.variants.get(variant)?;
    let swatch = zone_swatch(&PatternColor::from_variant(variant), &swatch_stone(open));
    let part = if matches!(color, PatternColor::Single(_)) {
        SwatchPart::Blend
    } else {
        tile_specs(color)
            .into_iter()
            .find(|tile| tile.slot == which)
            .map_or(SwatchPart::Primary, |tile| tile.part)
    };
    Some(swatch.part(part))
}

// ---- opening and closing ---------------------------------------------------------------------

/// Opens the picker for color tile `which` of the selected layer.
pub(super) fn open(ctx: &Ctx, which: i32) {
    rename::settle(ctx);
    let opened = with_open(|open| {
        let zone = open.session.selected();
        let pattern = open.session.pattern();
        let color = &pattern.zone(zone)?.color;
        let (lch, from_variant) = if matches!(color, PatternColor::Variant { .. }) {
            let swatch = zone_swatch(color, &swatch_stone(open));
            let part = tile_specs(color)
                .into_iter()
                .find(|tile| tile.slot == which)?
                .part;
            (rgb_to_lch(swatch.part(part)), true)
        } else {
            let slot = slot_for(color, which)?;
            (
                pattern
                    .color(pleochroma_cut_core::material::pattern::ColorRef { zone, slot })?
                    .lch,
                false,
            )
        };
        open.picker = Some(PickerState {
            zone,
            which,
            lch: clamped(lch),
            from_variant,
            failed: false,
            last: None,
            drafts: PickerDrafts::default(),
        });
        Some(())
    })
    .flatten();
    if opened.is_none() {
        return;
    }
    reset_fields(ctx);
    push_static(ctx);
    push_values(ctx);
    solve_now(ctx);
}

/// "Use Color": the picked color goes to the tile as one undo step. A typed text that reads is
/// part of it; while one does not read, nothing happens and the picker stays open.
pub(super) fn applied(ctx: &Ctx, state: &PickerState) {
    let Some(lch) = state.drafts.resolve(state.lch) else {
        push_values(ctx);
        return;
    };
    super::act(
        ctx,
        PatternAction::PickerApplied {
            zone: state.zone,
            which: state.which,
            lch,
            from_variant: state.from_variant,
        },
    );
    let still_open = with_open(|open| open.picker.take().is_some()).unwrap_or(false);
    if still_open {
        push::present(ctx);
    }
}

/// Closes the picker without changing the pattern.
pub(super) fn cancelled(ctx: &Ctx) {
    let _ = with_open(|open| open.picker = None);
    push::present(ctx);
}

// ---- the picture and the numbers --------------------------------------------------------------

/// Sets what stays the same while the picker is open: its title, the hue strip, the variant
/// chips and the slot.
fn push_static(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<ColorPatternModel>();
    let _ = with_open(|open| {
        let Some(state) = open.picker.clone() else {
            model.set_picker_open(false);
            return;
        };
        if let Some(zone) = open.session.pattern().zone(state.zone) {
            model.set_picker_title(picker_title(&zone.color, state.which).into());
        }
        model.set_picker_slot(state.which);
        if open.hue_strip.is_none() {
            open.hue_strip = Some(push::raster_image(&hue_strip(STRIP_SIZE.0, STRIP_SIZE.1)));
        }
        if let Some(strip) = &open.hue_strip {
            model.set_picker_hue_strip(strip.clone());
        }
        let stone = swatch_stone(open);
        let chips: Vec<PatternVariantChip> = open
            .variants
            .iter()
            .map(|variant| {
                let swatch = zone_swatch(&PatternColor::from_variant(variant), &stone);
                PatternVariantChip {
                    label: variant.label.as_str().into(),
                    along: paint(swatch.primary),
                    across: paint(swatch.across),
                }
            })
            .collect();
        model.set_picker_variants(ModelRc::new(VecModel::from(chips)));
        model.set_picker_open(true);
    });
}

/// Sets what follows the picked color: the numbers, the plane at its hue and the result row.
fn push_values(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<ColorPatternModel>();
    let _ = with_open(|open| {
        let Some(state) = open.picker.clone() else {
            model.set_picker_open(false);
            return;
        };
        let lch = state.lch;
        model.set_picker_l(f32_of(lch[0]));
        model.set_picker_c(f32_of(lch[1]));
        model.set_picker_h(f32_of(lch[2]));
        model.set_picker_hex(hex_of(lch).into());
        model.set_picker_problem(state.drafts.problem().unwrap_or_default().into());
        let invalid: Vec<bool> = PickerField::ALL
            .into_iter()
            .map(|field| state.drafts.is_invalid(field))
            .collect();
        model.set_picker_invalid(ModelRc::new(VecModel::from(invalid)));
        let degree = hue_degree(lch[2]);
        let plane = open.planes.get(degree).unwrap_or_else(|| {
            let made =
                push::raster_image(&picker_plane(f64::from(degree), PLANE_SIZE.0, PLANE_SIZE.1));
            open.planes.put(degree, made.clone());
            made
        });
        model.set_picker_plane(plane);

        // The color in the stone: the solved one when the cache has it, else the last one.
        let path_mm = open.path_mm;
        let solved = open.session.cache().get(&cache_key(lch, path_mm)).cloned();
        let mut last = state.last;
        if let Some(bands) = &solved {
            let color = ZoneColor::solved(lch, bands.clone());
            last = Some((
                color_swatch(&color, path_mm),
                delta_e(lch, lch_of_rows(bands, path_mm)),
            ));
            if let Some(picker) = open.picker.as_mut() {
                picker.last = last;
            }
        }
        let solving = solved.is_none() && !state.failed;
        let gamut = if in_srgb_gamut(lch) {
            ""
        } else {
            " Outside sRGB, so it is shown at its nearest color."
        };
        let text = match (last, state.failed) {
            (_, true) => "This color could not be worked out. Pick another one.".to_owned(),
            (Some((_, distance)), false) if !solving => format!(
                "In the stone at {path_mm:.1} mm. Closest absorption, \u{394}E {distance:.1}.{gamut}"
            ),
            (Some(_) | None, false) => format!("Working out the color in the stone.{gamut}"),
        };
        model.set_picker_result_from(paint(lch_to_rgb(lch)));
        model.set_picker_result_to(paint(last.map_or_else(|| lch_to_rgb(lch), |(rgb, _)| rgb)));
        model.set_picker_result_text(text.into());
        model.set_picker_solving(solving);
    });
}

// ---- changing the color ----------------------------------------------------------------------

/// Has every field write the picked color again, over whatever is typed in it.
fn reset_fields(ctx: &Ctx) {
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<ColorPatternModel>();
        model.set_picker_field_reset(model.get_picker_field_reset().wrapping_add(1));
    }
}

/// The whole color is now `lch` (the plane, the hue strip, a variant or the hex field): typed
/// text is superseded, the values are redrawn and solved a moment after the last change.
fn set_lch(ctx: &Ctx, lch: [f64; 3]) {
    let _ = with_open(|open| {
        if let Some(state) = open.picker.as_mut() {
            state.drafts.discard();
        }
    });
    reset_fields(ctx);
    store_lch(ctx, lch);
}

/// The picked color is now `lch`: redraws the values and solves it a moment after the last change.
fn store_lch(ctx: &Ctx, lch: [f64; 3]) {
    let lch = clamped(lch);
    let updated = with_open(|open| {
        let state = open.picker.as_mut()?;
        state.lch = lch;
        state.failed = false;
        Some(())
    })
    .flatten();
    if updated.is_none() {
        return;
    }
    push_values(ctx);
    let c = ctx.clone();
    super::RUNTIME.with(|rt| {
        rt.borrow()
            .picker_timer
            .start(TimerMode::SingleShot, DEBOUNCE, move || solve_now(&c));
    });
}

/// The picked color as it is now, if the picker is open.
fn current() -> Option<[f64; 3]> {
    with_open(|open| open.picker.as_ref().map(|state| state.lch)).flatten()
}

/// A drag on the plane: chroma from `x`, lightness from `y` (fractions of the picture); the hue
/// stays. A release solves at once.
pub(super) fn plane_pointer(ctx: &Ctx, x: f32, y: f32, phase: i32) {
    let Some(lch) = current() else {
        return;
    };
    let (x, y) = (f64::from(x).clamp(0.0, 1.0), f64::from(y).clamp(0.0, 1.0));
    set_lch(ctx, [100.0 * (1.0 - y), PLANE_MAX_CHROMA * x, lch[2]]);
    if phase == 2 {
        solve_now(ctx);
    }
}

/// A drag on the hue strip: the hue from `x` (a fraction of the strip); lightness and chroma stay.
pub(super) fn hue_pointer(ctx: &Ctx, x: f32, phase: i32) {
    let Some(lch) = current() else {
        return;
    };
    let hue = (f64::from(x).clamp(0.0, 1.0) * 360.0).min(MAX_HUE);
    set_lch(ctx, [lch[0], lch[1], hue]);
    if phase == 2 {
        solve_now(ctx);
    }
}

/// The text of field `field` (0 L, 1 C, 2 H, 3 hex) was edited.
fn field_edited(ctx: &Ctx, field: i32, text: &str) {
    let Some(field) = PickerField::from_index(field) else {
        return;
    };
    let _ = with_open(|open| {
        if let Some(state) = open.picker.as_mut() {
            state.drafts.edit(field, text);
        }
    });
    push_values(ctx);
}

/// Enter or a focus loss in field `field`: a text that reads becomes part of the picked color;
/// one that does not stays in the field and keeps "Use Color" off.
fn field_committed(ctx: &Ctx, field: i32) {
    let Some(field) = PickerField::from_index(field) else {
        return;
    };
    let committed = with_open(|open| {
        let state = open.picker.as_mut()?;
        Some(state.drafts.commit(field, state.lch))
    })
    .flatten();
    match committed {
        None => {}
        Some(Committed::Unchanged) => push_values(ctx),
        Some(Committed::Component(lch)) => {
            // The hex text is derived from L, C and H, so it is written again.
            if let Some(ui) = ctx.ui.upgrade() {
                let model = ui.global::<ColorPatternModel>();
                model.set_picker_hex_reset(model.get_picker_hex_reset().wrapping_add(1));
            }
            store_lch(ctx, lch);
        }
        Some(Committed::Color(lch)) => set_lch(ctx, lch),
    }
}

/// A variant chip was clicked: the variant's color for this tile's direction is picked.
pub(super) fn variant_picked(ctx: &Ctx, index: i32) {
    let rgb = with_open(|open| {
        let state = open.picker.as_ref()?;
        let color = &open.session.pattern().zone(state.zone)?.color;
        direction_rgb(open, color, state.which, usize::try_from(index).ok()?)
    })
    .flatten();
    if let Some(rgb) = rgb {
        set_lch(ctx, rgb_to_lch(rgb));
    }
}

// ---- solving ---------------------------------------------------------------------------------

/// Solves the picked color on the Worker unless the cache has it or another solve is running (its
/// delivery calls [`after_solve`], which asks again).
pub(super) fn solve_now(ctx: &Ctx) {
    // A pending debounce would submit the same color again and supersede this job.
    super::RUNTIME.with(|rt| rt.borrow().picker_timer.stop());
    let job = with_open(|open| {
        let lch = open.picker.as_ref()?.lch;
        (!open
            .session
            .cache()
            .contains_key(&cache_key(lch, open.path_mm))
            && !open.session.solving())
        .then_some((open.id, lch, open.path_mm))
    })
    .flatten();
    if let Some((id, lch, path_mm)) = job {
        colors::submit_picker(ctx, id, lch, path_mm);
    }
}

/// A solve was delivered: shows the picked color's result if the cache has it, says so when the
/// solve failed, else asks for it again (a newer solve may have taken its place).
pub(super) fn after_solve(ctx: &Ctx, failed: bool) {
    let state = with_open(|open| {
        let lch = open.picker.as_ref()?.lch;
        Some(
            open.session
                .cache()
                .contains_key(&cache_key(lch, open.path_mm)),
        )
    })
    .flatten();
    match state {
        None => {}
        Some(true) => push_values(ctx),
        Some(false) if failed => {
            let _ = with_open(|open| {
                if let Some(picker) = open.picker.as_mut() {
                    picker.failed = true;
                }
            });
            push_values(ctx);
        }
        Some(false) => solve_now(ctx),
    }
}

/// The picker's callbacks, registered from `callbacks::wire`.
pub(super) fn wire(ctx: &Ctx, model: &ColorPatternModel<'_>) {
    let c = ctx.clone();
    model.on_open_picker(move |tile| open(&c, tile));
    let c = ctx.clone();
    model.on_picker_lch_changed(move |lightness, chroma, hue| {
        set_lch(&c, [lightness, chroma, hue].map(f64::from));
    });
    let c = ctx.clone();
    model.on_picker_plane_pointer(move |x, y, phase| plane_pointer(&c, x, y, phase));
    let c = ctx.clone();
    model.on_picker_hue_pointer(move |x, phase| hue_pointer(&c, x, phase));
    let c = ctx.clone();
    model.on_picker_field_edited(move |field, text| field_edited(&c, field, text.as_str()));
    let c = ctx.clone();
    model.on_picker_field_committed(move |field| field_committed(&c, field));
    let c = ctx.clone();
    model.on_picker_variant_picked(move |index| variant_picked(&c, index));
    let c = ctx.clone();
    model.on_picker_applied(move || {
        let state = with_open(|open| open.picker.clone()).flatten();
        if let Some(state) = state {
            applied(&c, &state);
        }
    });
    let c = ctx.clone();
    model.on_picker_cancelled(move || cancelled(&c));
}
