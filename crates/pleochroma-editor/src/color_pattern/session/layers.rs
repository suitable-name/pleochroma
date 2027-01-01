//! The gallery, layer-row and zone-color arms of [`PatternSession::apply`]: the template,
//! typical-pattern and preset tiles, the preset name field, the layer list and the color
//! controls.

use super::{NARROW_BANDS_NOTE, PatternContext, PatternSession, Turn, same, variants_of};
use crate::color_pattern::{
    edit,
    form::{host_form, slot_for, slots_of},
    model::{from_display, param_specs, size_spec},
    order::{Remap, flip},
    presets::{gallery_preset_at, gallery_templates, is_built_in_name},
    undo::EditKey,
    zone_rows::ShapeKind,
};
use pleochroma_cut_core::material::pattern::{
    ColorPattern, ColorRef, TemplateId, ZoneColor, typical_patterns,
};

/// The stored index of the top layer of `pattern`: what a new pattern selects.
const fn top_layer(pattern: &ColorPattern) -> usize {
    pattern.zones.len()
}

// ---- gallery: templates, typical patterns, presets --------------------------------------------

/// "Start From...": opens the gallery.
pub(super) fn open_gallery(session: &mut PatternSession) -> Turn {
    session.open.gallery = true;
    Turn::changed()
}

/// Closes the gallery.
pub(super) fn close_gallery(session: &mut PatternSession) -> Turn {
    session.leave_gallery();
    Turn::changed()
}

/// Closes the gallery and, if a pattern was built, puts it in place as one undo step with its
/// top layer selected.
fn pick_from_gallery(
    session: &mut PatternSession,
    pattern: Option<ColorPattern>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    session.leave_gallery();
    let next = pattern.map(|pattern| {
        let top = top_layer(&pattern);
        (pattern, top)
    });
    let changed = session.edit_select(next, None, Remap::Clear, now_ms, path_mm);
    Turn {
        changed: true,
        edited: changed,
        ..Turn::none()
    }
}

/// A template tile was picked (an index into [`gallery_templates`]).
pub(super) fn template_picked(
    session: &mut PatternSession,
    index: usize,
    ctx: &PatternContext<'_>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let Some(id) = gallery_templates(&ctx.host.name).get(index).copied() else {
        return Turn::none();
    };
    let next = edit::with_template(&session.pattern, id, ctx.stone_width_mm, ctx.rank);
    let mut turn = pick_from_gallery(session, Some(next), now_ms, path_mm);
    // The Watermelon Tourmaline lesson waits for this template.
    if id == TemplateId::Watermelon {
        session.choices.watermelon_picked = true;
        turn.event = Some(crate::guide::viewing_events::PATTERN_TEMPLATE_PICKED);
    }
    turn
}

/// A tile of the "Typical for ..." section was picked: the stone's species' pattern, built on
/// the color the stone has without a pattern.
pub(super) fn typical_picked(
    session: &mut PatternSession,
    index: usize,
    ctx: &PatternContext<'_>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let Some(entry) = typical_patterns(&ctx.host.name).get(index).copied() else {
        return Turn::none();
    };
    let variants = variants_of(ctx);
    let next = edit::with_typical(
        &session.pattern,
        &entry,
        &session.own,
        &variants,
        ctx.stone_width_mm,
    );
    let mut turn = pick_from_gallery(session, Some(next), now_ms, path_mm);
    if entry.template == TemplateId::Watermelon {
        session.choices.watermelon_picked = true;
        turn.event = Some(crate::guide::viewing_events::PATTERN_TEMPLATE_PICKED);
    }
    turn
}

/// A tile of My Presets was picked (an index into `gallery_presets`).
pub(super) fn preset_picked(
    session: &mut PatternSession,
    index: usize,
    ctx: &PatternContext<'_>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let Some(preset) = i32::try_from(index)
        .ok()
        .and_then(|index| gallery_preset_at(ctx.presets, index))
    else {
        return Turn::none();
    };
    let next = edit::with_preset(&session.pattern, &preset.pattern, ctx.stone_width_mm);
    pick_from_gallery(session, Some(next), now_ms, path_mm)
}

/// "Save Current...": opens the name field. The caller fills it with
/// [`crate::color_pattern::presets::suggested_name`].
pub(super) fn save_preset(session: &mut PatternSession) -> Turn {
    session.open.naming_preset = true;
    session.delete_prompt = None;
    // A newly opened field has no answered question.
    session.replace_preset = None;
    session.name_refusal = None;
    Turn::changed()
}

/// A name the field cannot save: the sentence stays under it until the name is edited.
fn refused_name(session: &mut PatternSession, sentence: String) -> Turn {
    session.replace_preset = None;
    session.name_refusal = Some(sentence.clone());
    Turn {
        changed: true,
        message: Some(sentence),
        ..Turn::none()
    }
}

/// The name field's Save (or Enter).
///
/// The name is checked against the built-in names and the stored presets of `ctx`: a taken
/// name is never replaced without a second Save of the same name, and a stored preset this
/// build cannot read is never replaced. A `None` message means the caller writes the preset
/// through its store.
pub(super) fn preset_name_committed(
    session: &mut PatternSession,
    name: &str,
    ctx: &PatternContext<'_>,
) -> Turn {
    let name = name.trim();
    if name.is_empty() {
        return refused_name(session, "Give the preset a name.".to_owned());
    }
    if !session.can_store(ctx) {
        let sentence = "Finish the pattern before saving it as a preset.";
        return refused_name(session, sentence.to_owned());
    }
    if is_built_in_name(name) {
        let sentence = "That name belongs to a built-in preset. Choose another one.";
        return refused_name(session, sentence.to_owned());
    }
    if let Some((stored, _)) = ctx
        .unreadable
        .iter()
        .find(|(existing, _)| existing.eq_ignore_ascii_case(name))
    {
        let sentence = format!(
            "The preset '{stored}' was saved by a newer version or is damaged, so it is kept."
        );
        return refused_name(session, sentence);
    }
    let wanted = name.to_ascii_lowercase();
    let confirmed = session.replace_preset.as_deref() == Some(wanted.as_str());
    if let Some((stored, _)) = ctx
        .presets
        .iter()
        .find(|(existing, _)| existing.eq_ignore_ascii_case(name))
        && !confirmed
    {
        let sentence =
            format!("A preset called '{stored}' exists already. Press Replace to overwrite it.");
        let turn = refused_name(session, sentence);
        session.replace_preset = Some(wanted);
        return turn;
    }
    session.open.naming_preset = false;
    session.replace_preset = None;
    session.name_refusal = None;
    Turn::changed()
}

/// The name field's Cancel.
pub(super) fn preset_name_cancelled(session: &mut PatternSession) -> Turn {
    session.open.naming_preset = false;
    session.replace_preset = None;
    session.name_refusal = None;
    Turn::changed()
}

// ---- layers -----------------------------------------------------------------------------------

/// A layer row was picked.
pub(super) fn select_row(session: &mut PatternSession, row: usize) -> Turn {
    if let Some(stored) = session.stored_of(row) {
        session.selected_zone = stored;
    }
    Turn::changed()
}

/// "Add" with the shape at `shape_index` of the menu: the new layer goes on top and is selected.
pub(super) fn add_zone(
    session: &mut PatternSession,
    shape_index: usize,
    ctx: &PatternContext<'_>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let Some(kind) = i32::try_from(shape_index)
        .ok()
        .and_then(ShapeKind::from_index)
    else {
        return Turn::none();
    };
    let next = edit::add_zone(&session.pattern, kind, ctx.stone_width_mm)
        .map(|(mut next, index)| {
            // A new zone starts in the form the material's rank asks for, so it is never a
            // legacy one.
            next.set_color_form(index, host_form(ctx.rank));
            (next.with_required_version(), index)
        })
        .ok();
    let added = Remap::Insert(session.pattern.zones.len() + 1);
    let changed = session.edit_select(next, None, added, now_ms, path_mm);
    Turn::edited(changed)
}

/// The duplicate of the layer in row `row`, which goes right above it and is selected.
pub(super) fn duplicate_row(
    session: &mut PatternSession,
    row: usize,
    ctx: &PatternContext<'_>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let Some(stored) = session.stored_of(row) else {
        return Turn::none();
    };
    // The copy sits right after the original, so the zones above it move up by one.
    let next = edit::duplicate_zone(&session.pattern, stored, ctx.stone_width_mm).ok();
    let changed = session.edit_select(next, None, Remap::Insert(stored + 1), now_ms, path_mm);
    Turn::edited(changed)
}

/// "Delete" of the layer in row `row`. The layer below it is selected when it was selected.
pub(super) fn delete_row(
    session: &mut PatternSession,
    row: usize,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let Some(stored) = session.stored_of(row) else {
        return Turn::none();
    };
    let next = edit::delete_zone(&session.pattern, stored).map(|pattern| {
        let selected = session.selected();
        let keep = match selected.cmp(&stored) {
            std::cmp::Ordering::Less => selected,
            std::cmp::Ordering::Equal => stored - 1,
            std::cmp::Ordering::Greater => selected - 1,
        };
        (pattern, keep)
    });
    let changed = session.edit_select(next, None, Remap::Remove(stored), now_ms, path_mm);
    Turn::edited(changed)
}

/// Moves the layer in row `row` one place: `delta` -1 up the list (toward the top), +1 down.
pub(super) fn move_row(
    session: &mut PatternSession,
    row: usize,
    delta: i32,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let Some(stored) = session.stored_of(row) else {
        return Turn::none();
    };
    // The list is the stored order upside down: up the list is up the stack (a higher index).
    let to = if delta < 0 {
        stored + 1
    } else {
        stored.saturating_sub(1)
    };
    let next = edit::move_zone(&session.pattern, stored, -delta);
    let changed = session.edit_select(
        next,
        None,
        Remap::Move { from: stored, to },
        now_ms,
        path_mm,
    );
    Turn::edited(changed)
}

/// The drag of a card: the layer in row `from` ends up in row `to` (the base's row is never a
/// target). One undo step, however far it travels.
pub(super) fn reorder_row(
    session: &mut PatternSession,
    from_row: usize,
    to_row: usize,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let Some(from) = session.stored_of(from_row) else {
        return Turn::none();
    };
    let zones = session.pattern.zones.len();
    // Rows run 0 (top) to `zones` (the base); the base cannot be passed.
    let to = flip(to_row.min(zones.saturating_sub(1)), zones);
    let next = edit::reorder_zone(&session.pattern, from, to);
    let changed = session.edit_select(next, None, Remap::Move { from, to }, now_ms, path_mm);
    Turn::edited(changed)
}

/// The eye of the layer in row `row`: hides it in the pictures or shows it again. Nothing is
/// stored and nothing is undoable.
pub(super) fn toggle_hidden(session: &mut PatternSession, row: usize) -> Turn {
    if let Some(id) = session
        .stored_of(row)
        .and_then(|stored| session.layers.id_at(stored))
    {
        session.hidden.toggle(id);
    }
    Turn::changed()
}

/// The name of the layer in row `row` was committed.
pub(super) fn rename_row(
    session: &mut PatternSession,
    row: usize,
    name: &str,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let Some(stored) = session.stored_of(row) else {
        return Turn::none();
    };
    let next = edit::rename_zone(&session.pattern, stored, name);
    let changed = session.edit(next, None, now_ms, path_mm);
    Turn::edited(changed)
}

/// The Shape icons of the selected zone (Advanced).
pub(super) fn shape_changed(
    session: &mut PatternSession,
    index: usize,
    ctx: &PatternContext<'_>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let Some(kind) = i32::try_from(index).ok().and_then(ShapeKind::from_index) else {
        return Turn::none();
    };
    let next = edit::change_shape(
        &session.pattern,
        session.selected(),
        kind,
        ctx.stone_width_mm,
    );
    let changed = session.edit(next, None, now_ms, path_mm);
    Turn::edited(changed)
}

/// A parameter slider of the selected zone (Advanced).
pub(super) fn param_changed(
    session: &mut PatternSession,
    row: usize,
    value: f64,
    ctx: &PatternContext<'_>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let zone = session.selected();
    let relative = session.pattern.relative_to_stone;
    let width = ctx.stone_width_mm;
    let next = (|| {
        let spec = param_specs(session.pattern.zone(zone)?, relative, width)
            .into_iter()
            .nth(row)?;
        if same(spec.value, value) {
            return None;
        }
        edit::with_param(
            &session.pattern,
            zone,
            spec.parameter,
            from_display(spec.parameter, value, relative),
        )
    })();
    let changed = session.edit(next, Some(EditKey::Param { zone, row }), now_ms, path_mm);
    Turn::edited(changed)
}

/// The Size slider of the selected zone.
pub(super) fn size_changed(
    session: &mut PatternSession,
    value: f64,
    ctx: &PatternContext<'_>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let zone = session.selected();
    let relative = session.pattern.relative_to_stone;
    let width = ctx.stone_width_mm;
    let next = (|| {
        let spec = size_spec(&session.pattern.zone(zone)?.shape, relative, width)?;
        if same(spec.value, value) {
            return None;
        }
        edit::with_zone_size(&session.pattern, zone, value)
    })();
    let changed = session.edit(next, Some(EditKey::Size { zone }), now_ms, path_mm);
    Turn::edited(changed)
}

// ---- colors -----------------------------------------------------------------------------------

/// "Convert" of a legacy one-color zone: it takes the form of the material's rank, keeping its
/// colors.
pub(super) fn convert_legacy(
    session: &mut PatternSession,
    ctx: &PatternContext<'_>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let next = edit::with_color_form(&session.pattern, session.selected(), host_form(ctx.rank));
    let changed = session.edit(next, None, now_ms, path_mm);
    Turn::edited(changed)
}

/// The From Variant menu of the selected zone.
///
/// Entry 0 is Custom Color, which turns the variant the zone holds into a picked color. Entry
/// `n` copies variant `n - 1` of the material into the zone.
pub(super) fn variant_picked(
    session: &mut PatternSession,
    index: usize,
    ctx: &PatternContext<'_>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let zone = session.selected();
    let mut resolves = false;
    let next = if index == 0 {
        resolves = edit::custom_color_resolves(&session.pattern, zone);
        session.custom_of(zone, ctx, path_mm)
    } else {
        variants_of(ctx)
            .get(index - 1)
            .and_then(|variant| edit::with_variant(&session.pattern, zone, variant))
    };
    let changed = session.edit(next, None, now_ms, path_mm);
    let mut turn = Turn::edited(changed);
    if changed && resolves {
        turn.message = Some(NARROW_BANDS_NOTE.to_owned());
    }
    turn
}

/// The picker's "Use Color" value: the stored zone, the color tile (`PatternColorTile.slot`),
/// the picked `[L*, C*, h]` and whether the zone held a variant. It is what
/// [`super::PatternAction::PickerApplied`] carries.
#[derive(Clone, Copy)]
pub(super) struct PickedColor {
    pub(super) zone: usize,
    pub(super) which: i32,
    pub(super) lch: [f64; 3],
    pub(super) from_variant: bool,
}

/// "Use Color" of the picker: the picked color goes to the tile as one undo step.
pub(super) fn picker_applied(
    session: &mut PatternSession,
    pick: &PickedColor,
    ctx: &PatternContext<'_>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let next = picked_pattern(session, pick, ctx, path_mm);
    let changed = session.edit(next, None, now_ms, path_mm);
    Turn::edited(changed)
}

/// The pattern with the picked color in its tile; `None` when that changes nothing. A variant
/// zone becomes a picked color first.
fn picked_pattern(
    session: &PatternSession,
    pick: &PickedColor,
    ctx: &PatternContext<'_>,
    path_mm: f64,
) -> Option<ColorPattern> {
    let PickedColor {
        zone,
        which,
        lch,
        from_variant,
    } = *pick;
    let mut next = if from_variant {
        session.custom_of(zone, ctx, path_mm)?
    } else {
        session.pattern.clone()
    };
    let slot = slot_for(&next.zone(zone)?.color, which);
    let Some(slot) = slot else {
        if !from_variant {
            return None;
        }
        // The picked tile was the one overall color of a variant, which the converted zone has
        // no tile for. Every ray of the new form starts from the picked color, so Use Color
        // never commits the conversion without the value.
        let slots = slots_of(&next.zone(zone)?.color);
        for &slot in slots {
            let at = ColorRef { zone, slot };
            next.set_color(at, ZoneColor::unsolved(lch));
        }
        return Some(next);
    };
    let at = ColorRef { zone, slot };
    if !from_variant
        && next
            .color(at)?
            .lch
            .iter()
            .zip(lch)
            .all(|(old, new)| (old - new).abs() < 1e-4)
    {
        return None;
    }
    next.set_color(at, ZoneColor::unsolved(lch)).then_some(next)
}
