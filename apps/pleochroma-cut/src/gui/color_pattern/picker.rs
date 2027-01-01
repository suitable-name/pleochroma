//! The window's color picker: an `LCh` plane (chroma to the right, lightness up) at the current
//! hue, a hue strip, number fields for L, C and H, a hex field, the material's variants as chips,
//! and the color as it comes out in the stone.
//!
//! The picker edits one color tile of the selected layer. Every change redraws the values at
//! once; the color in the stone needs a solve (`colors::SolveWorker`), which starts about
//! [`DEBOUNCE`] after the last change, so a drag on the plane stays smooth and the result row
//! shows the last solved color with "working it out" until the new one arrives. A solved color
//! goes into the session's cache, so "Use Color" stores it already solved.
//!
//! A tile of a variant zone opens the picker on the variant's color for that direction; using
//! the color turns the zone into a picked color (one undo step), as the "Custom color" entry of
//! the From variant list does.

use super::{
    actions,
    colors::{SolveFor, cache_key, color_swatch, lch_of_rows, lch_to_rgb, zone_swatch},
    pictures::{self, PictureJob},
    rename,
    session::{Host, Session, WeakHostSlot, on_host_cb, with_session},
};
use crate::{ColorPatternModel, ColorPatternWindow, PatternVariantChip};
use pleochroma_cut_core::material::pattern::{ColorRef, PatternColor, ZoneColor};
use pleochroma_editor::color_pattern::{
    form::{SwatchPart, picker_title, slot_for, tile_specs},
    lch::{PLANE_MAX_CHROMA, delta_e, in_srgb_gamut, rgb_to_lch},
    model::f32_of,
    picker_draft::{Committed, PickerDrafts, PickerField, clamped, hex_of},
    session::PatternAction,
};
use slint::{Color, ComponentHandle, Image, ModelRc, TimerMode, VecModel};
use std::time::Duration;

#[cfg(test)]
mod solve_tests;

/// How long the solve waits after the last change of the picked color.
const DEBOUNCE: Duration = Duration::from_millis(150);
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

/// The whole hue degree the plane is drawn for (the planes are cached per degree).
pub(super) fn hue_degree(hue: f64) -> i32 {
    pleochroma::cast::f64_to_i32(hue.rem_euclid(360.0).round()) % 360
}

/// The swatch of a variant's direction that tile `which` of a zone holding `color` shows.
fn direction_rgb(
    session: &Session,
    color: &PatternColor,
    which: i32,
    variant: usize,
) -> Option<[u8; 3]> {
    let variant = session.variants.get(variant)?;
    let swatch = zone_swatch(
        &PatternColor::from_variant(variant),
        &session.swatch_stone(),
    );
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
pub(super) fn open(host: &Host, which: i32) {
    rename::settle_typed(host);
    let opened = with_session(host, |session| {
        let zone = session.core.selected();
        let color = &session.core.pattern().zone(zone)?.color;
        let (lch, from_variant) = if matches!(color, PatternColor::Variant { .. }) {
            let swatch = zone_swatch(color, &session.swatch_stone());
            let part = tile_specs(color)
                .into_iter()
                .find(|tile| tile.slot == which)?
                .part;
            (rgb_to_lch(swatch.part(part)), true)
        } else {
            let slot = slot_for(color, which)?;
            (
                session.core.pattern().color(ColorRef { zone, slot })?.lch,
                false,
            )
        };
        session.picker = Some(PickerState {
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
    reset_fields(host);
    push_static(host);
    push_values(host);
    solve_now(host);
    // Done goes off while the picker is open.
    actions::present(host);
}

/// "Use Color": the picked color goes to the tile as one undo step. A typed text that reads is
/// part of it; while one does not read, nothing happens and the picker stays open.
fn applied(host: &Host) {
    let Some(mut state) = with_session(host, |session| session.picker.clone()).flatten() else {
        return;
    };
    let Some(lch) = state.drafts.resolve(state.lch) else {
        push_values(host);
        return;
    };
    state.lch = lch;
    actions::act(host, applied_action(&state));
    // A pick that changed nothing leaves the picker open in the session: it closes too.
    let still_open = with_session(host, |session| session.picker.take().is_some());
    if still_open == Some(true) {
        actions::present(host);
    }
}

/// What "Use Color" asks of the shared session.
const fn applied_action(state: &PickerState) -> PatternAction {
    PatternAction::PickerApplied {
        zone: state.zone,
        which: state.which,
        lch: state.lch,
        from_variant: state.from_variant,
    }
}

/// Closes the picker without changing the pattern.
pub(super) fn cancelled(host: &Host) {
    with_session(host, |session| session.picker = None);
    actions::present(host);
}

// ---- the picture and the numbers --------------------------------------------------------------

/// Sets what stays the same while the picker is open: its title, the hue strip, the variant
/// chips and the slot.
fn push_static(host: &Host) {
    let model = host.window.global::<ColorPatternModel>();
    let Ok(mut guard) = host.session.try_borrow_mut() else {
        return;
    };
    let Some(session) = guard.as_mut() else {
        return;
    };
    let Some(state) = session.picker.clone() else {
        model.set_picker_open(false);
        return;
    };
    let color = session
        .core
        .pattern()
        .zone(state.zone)
        .map(|zone| zone.color.clone());
    if let Some(color) = &color {
        model.set_picker_title(picker_title(color, state.which).into());
    }
    model.set_picker_slot(state.which);
    // A job of an earlier picker may have been replaced, so the plane is asked anew. What is not
    // held yet shows empty until it arrives.
    session.plane_asked = None;
    if session.planes.get(hue_degree(state.lch[2])).is_none() {
        model.set_picker_plane(Image::default());
    }
    model.set_picker_hue_strip(session.hue_strip.clone().unwrap_or_default());
    let stone = session.swatch_stone();
    let chips: Vec<PatternVariantChip> = session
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
}

/// Sets what follows the picked color: the numbers, the plane at its hue and the result row.
fn push_values(host: &Host) {
    let model = host.window.global::<ColorPatternModel>();
    let Ok(mut guard) = host.session.try_borrow_mut() else {
        return;
    };
    let Some(session) = guard.as_mut() else {
        return;
    };
    let Some(state) = session.picker.clone() else {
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
    let mut job = None;
    if let Some(plane) = session.planes.get(degree) {
        model.set_picker_plane(plane);
    } else if session.plane_asked != Some(degree) {
        session.plane_asked = Some(degree);
        job = Some(PictureJob::Plane {
            session: session.id,
            degree,
            strip: session.hue_strip.is_none(),
        });
    }
    let id = session.id;

    // The color in the stone: the solved one when the cache has it, else the last one.
    let path_mm = session.path_mm;
    let solved = session.core.cache().get(&cache_key(lch, path_mm)).cloned();
    let mut last = state.last;
    if let Some(bands) = &solved {
        let color = ZoneColor::solved(lch, bands.clone());
        last = Some((
            color_swatch(&color, path_mm),
            delta_e(lch, lch_of_rows(bands, path_mm)),
        ));
        if let Some(open) = session.picker.as_mut() {
            open.last = last;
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
    drop(guard);
    if let Some(job) = job
        && let Err(sentence) = host.preview.pictures.submit(job)
    {
        pictures::not_drawn(host, id, &sentence);
    }
}

// ---- changing the color ----------------------------------------------------------------------

/// Has every field write the picked color again, over whatever is typed in it.
fn reset_fields(host: &Host) {
    let model = host.window.global::<ColorPatternModel>();
    model.set_picker_field_reset(model.get_picker_field_reset().wrapping_add(1));
}

/// The whole color is now `lch` (the plane, the hue strip, a variant or the hex field): typed
/// text is superseded, the values are redrawn and solved a moment after the last change.
fn set_lch(host: &Host, lch: [f64; 3]) {
    with_session(host, |session| {
        if let Some(state) = session.picker.as_mut() {
            state.drafts.discard();
        }
    });
    reset_fields(host);
    store_lch(host, lch);
}

/// The picked color is now `lch`: redraws the values and solves it a moment after the last change.
fn store_lch(host: &Host, lch: [f64; 3]) {
    let lch = clamped(lch);
    let open = with_session(host, |session| {
        let state = session.picker.as_mut()?;
        state.lch = lch;
        state.failed = false;
        Some(())
    })
    .flatten();
    if open.is_none() {
        return;
    }
    push_values(host);
    let slot = host.slot.clone();
    host.picker_timer
        .start(TimerMode::SingleShot, DEBOUNCE, move || {
            slot.on_host(|host| solve_now(host));
        });
}

/// The picked color as it is now, if the picker is open.
fn current(host: &Host) -> Option<[f64; 3]> {
    with_session(host, |session| {
        session.picker.as_ref().map(|state| state.lch)
    })
    .flatten()
}

/// A drag on the plane: chroma from `x`, lightness from `y` (fractions of the picture); the hue
/// stays. A release solves at once.
fn plane_pointer(host: &Host, x: f32, y: f32, phase: i32) {
    let Some(lch) = current(host) else {
        return;
    };
    let (x, y) = (f64::from(x).clamp(0.0, 1.0), f64::from(y).clamp(0.0, 1.0));
    set_lch(host, [100.0 * (1.0 - y), PLANE_MAX_CHROMA * x, lch[2]]);
    if phase == 2 {
        solve_now(host);
    }
}

/// A drag on the hue strip: the hue from `x` (a fraction of the strip); lightness and chroma stay.
fn hue_pointer(host: &Host, x: f32, phase: i32) {
    let Some(lch) = current(host) else {
        return;
    };
    let hue = (f64::from(x).clamp(0.0, 1.0) * 360.0).min(MAX_HUE);
    set_lch(host, [lch[0], lch[1], hue]);
    if phase == 2 {
        solve_now(host);
    }
}

/// The text of field `field` (0 L, 1 C, 2 H, 3 hex) was edited.
fn field_edited(host: &Host, field: i32, text: &str) {
    let Some(field) = PickerField::from_index(field) else {
        return;
    };
    with_session(host, |session| {
        if let Some(state) = session.picker.as_mut() {
            state.drafts.edit(field, text);
        }
    });
    push_values(host);
}

/// Enter or a focus loss in field `field`: a text that reads becomes part of the picked color;
/// one that does not stays in the field and keeps "Use Color" off.
fn field_committed(host: &Host, field: i32) {
    let Some(field) = PickerField::from_index(field) else {
        return;
    };
    let committed = with_session(host, |session| {
        let state = session.picker.as_mut()?;
        Some(state.drafts.commit(field, state.lch))
    })
    .flatten();
    match committed {
        None => {}
        Some(Committed::Unchanged) => push_values(host),
        Some(Committed::Component(lch)) => {
            // The hex text is derived from L, C and H, so it is written again.
            let model = host.window.global::<ColorPatternModel>();
            model.set_picker_hex_reset(model.get_picker_hex_reset().wrapping_add(1));
            store_lch(host, lch);
        }
        Some(Committed::Color(lch)) => set_lch(host, lch),
    }
}

/// A variant chip was clicked: the variant's color for this tile's direction is picked.
fn variant_picked(host: &Host, index: i32) {
    let rgb = with_session(host, |session| {
        let state = session.picker.as_ref()?;
        let color = &session.core.pattern().zone(state.zone)?.color;
        direction_rgb(session, color, state.which, usize::try_from(index).ok()?)
    })
    .flatten();
    if let Some(rgb) = rgb {
        set_lch(host, rgb_to_lch(rgb));
    }
}

// ---- solving ---------------------------------------------------------------------------------

/// What the picker does when a solve ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    /// The picked color is solved: show it.
    Show,
    /// The solve of the picked color failed: say so.
    Failed,
    /// Ask for the picked color again.
    SolveAgain,
}

/// What follows a solve for `purpose` while the picker shows `lch`; `solved`: the cache has
/// `lch`; `failed`: the request failed.
fn after(solved: bool, failed: bool, purpose: SolveFor, lch: [f64; 3], path_mm: f64) -> After {
    let ours = matches!(
        purpose,
        SolveFor::Pick(picked) if cache_key(picked, path_mm) == cache_key(lch, path_mm)
    );
    if solved {
        After::Show
    } else if failed && ours {
        After::Failed
    } else {
        After::SolveAgain
    }
}

/// Solves the picked color on the worker unless the cache has it, the worker is on it already, or
/// the pattern's colors are being solved (their delivery calls [`after_solve`], which asks
/// again).
pub(super) fn solve_now(host: &Host) {
    // A solve that is asked for now makes the waiting one needless.
    host.picker_timer.stop();
    let job = with_session(host, |session| {
        let lch = session.picker.as_ref()?.lch;
        let cached = session
            .core
            .cache()
            .contains_key(&cache_key(lch, session.path_mm));
        (!cached && !session.core.solving()).then_some((lch, session.path_mm))
    })
    .flatten();
    if let Some((lch, path_mm)) = job
        && !host.solver.works_on(lch, path_mm)
    {
        actions::solve(host, vec![lch], SolveFor::Pick(lch));
    }
}

/// A solve was delivered: shows the picked color's result if the cache has it, says so when the
/// solve of this color failed, else asks for it again (a newer solve may have taken its place).
pub(super) fn after_solve(host: &Host, purpose: SolveFor, failed: bool) {
    let next = with_session(host, |session| {
        let lch = session.picker.as_ref()?.lch;
        let path_mm = session.path_mm;
        let solved = session
            .core
            .cache()
            .contains_key(&cache_key(lch, path_mm));
        Some(after(solved, failed, purpose, lch, path_mm))
    })
    .flatten();
    match next {
        None => {}
        Some(After::Show) => push_values(host),
        Some(After::Failed) => {
            with_session(host, |session| {
                if let Some(state) = session.picker.as_mut() {
                    state.failed = true;
                }
            });
            push_values(host);
        }
        Some(After::SolveAgain) => solve_now(host),
    }
}

/// Registers the picker's callbacks.
pub(super) fn wire(window: &ColorPatternWindow, slot: &WeakHostSlot) {
    let model = window.global::<ColorPatternModel>();
    model.on_open_picker(on_host_cb!(slot, host, |tile| open(host, tile)));
    model.on_picker_lch_changed(on_host_cb!(slot, host, |lightness, chroma, hue| {
        set_lch(host, [lightness, chroma, hue].map(f64::from));
    }));
    model.on_picker_plane_pointer(on_host_cb!(slot, host, |x, y, phase| plane_pointer(
        host, x, y, phase
    )));
    model.on_picker_hue_pointer(on_host_cb!(slot, host, |x, phase| hue_pointer(
        host, x, phase
    )));
    model.on_picker_field_edited(on_host_cb!(slot, host, |field, text| field_edited(
        host,
        field,
        text.as_str()
    )));
    model.on_picker_field_committed(on_host_cb!(slot, host, |field| field_committed(
        host, field
    )));
    model.on_picker_variant_picked(on_host_cb!(slot, host, |index| variant_picked(host, index)));
    model.on_picker_applied(on_host_cb!(slot, host, || applied(host)));
    model.on_picker_cancelled(on_host_cb!(slot, host, || cancelled(host)));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Use Color on the one overall tile of a variant zone, on a pleochroic material,
    /// commits the conversion WITH the picked value in every ray. The converted zone has no
    /// slot 0, so keeping the conversion only would lose the value.
    #[test]
    fn using_a_color_on_a_variant_tile_keeps_the_picked_value() {
        use pleochroma::optics::materials::{GemMaterial, variants::built_in_variants};
        use pleochroma_cut_core::material::pattern::{OwnColor, PatternAxis, TemplateId, template};
        use pleochroma_editor::color_pattern::form::slots_of;
        let yellow = built_in_variants("Sapphire")
            .into_iter()
            .find(|variant| variant.key == "sapphire.yellow")
            .expect("sapphire has a yellow variant");
        let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        pattern.zones[0].color = PatternColor::from_variant(&yellow);
        let mut session = Session::blank(
            pattern,
            GemMaterial::sapphire(),
            OwnColor::single([50.0, 30.0, 100.0]),
        );
        session.rank = pleochroma::optics::materials::variants::TensorRank::Uniaxial;
        let picked = [41.0, 33.0, 77.0];
        let state = PickerState {
            zone: 1,
            which: 0,
            lch: picked,
            from_variant: true,
            failed: false,
            last: None,
            drafts: PickerDrafts::default(),
        };
        let outcome = session.apply(applied_action(&state), 0.0);
        assert!(outcome.changed, "the pick changes the zone");
        let next = session.core.pattern();
        let color = &next.zone(1).expect("zone").color;
        let rays = slots_of(color);
        assert!(
            rays.len() > 1,
            "converted to the material's form: {color:?}"
        );
        for &slot in rays {
            let at = ColorRef { zone: 1, slot };
            assert_eq!(next.color(at).expect("ray").lch, picked, "{slot:?}");
        }
    }

    #[test]
    fn the_picker_survives_the_slice_rail_and_its_color_is_used() {
        use crate::gui::color_pattern::test_host;
        use pleochroma_editor::color_pattern::form::slots_of;
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            let open = |t: &test_host::TestHost| t.model().get_picker_open();
            t.model().invoke_select_layer(t.layer_id(2));
            t.model().invoke_open_picker(0);
            assert_eq!(
                t.model().get_save_refusal(),
                "Finish or cancel the color picker first."
            );
            t.model().invoke_picker_lch_changed(45.0, 55.0, 20.0);
            t.model().invoke_slice_changed(0.3);
            t.model().invoke_view_changed(2);
            assert!(open(&t) && t.read(|s| s.picker.is_some()));

            // The picker's solve lands before the color is used.
            let picked = [45.0, 55.0, 20.0];
            actions::solve_ended(
                &t.host,
                vec![(picked, vec![[600.0, 40.0, 0.5]])],
                SolveFor::Pick(picked),
                None,
            );
            t.model().invoke_picker_applied();
            assert!(!open(&t) && t.read(|s| s.picker.is_none()));
            assert_eq!(t.model().get_save_refusal(), "");
            t.read(|s| {
                let pattern = s.core.pattern();
                let color = &pattern.zone(1).expect("the layer").color;
                let slot = slots_of(color)[0];
                let lch = pattern.color(ColorRef { zone: 1, slot }).expect("a color").lch;
                for (got, want) in lch.iter().zip([45.0, 55.0, 20.0]) {
                    assert!((got - want).abs() < 1e-4, "{lch:?}");
                }
                assert!(s.core.can_undo());
            });

            // Another layer ends the pick.
            t.model().invoke_open_picker(0);
            assert!(open(&t));
            t.model().invoke_select_layer(t.layer_id(0));
            assert!(!open(&t) && t.read(|s| s.picker.is_none()));
        });
    }

    #[test]
    fn the_plane_is_drawn_per_whole_degree() {
        assert_eq!(hue_degree(354.4), 354);
        assert_eq!(hue_degree(359.6), 0);
        assert_eq!(hue_degree(-0.4), 0);
    }
}
