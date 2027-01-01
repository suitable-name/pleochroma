//! The edits of a Color Pattern, as pure functions.
//!
//! Each takes the current pattern and returns the changed one (`None`: nothing to change or not
//! possible). The front end's window handlers put the result through the undo stack and the
//! validation.
//!
//! Geometry is in the unit the pattern holds: a stone one unit wide when it is "Scales With
//! Stone", millimeters when it is "Fixed in mm". `stone_width_mm` converts a default written
//! for one unit.

use super::{
    form::{form_of, host_form},
    model::{
        ADD_ZONE_HINT, default_shape, kind_of, new_zone_lch, new_zone_name, scale_shape, set_param,
        with_size,
    },
    zone_rows::ShapeKind,
};
use pleochroma::optics::{
    absorption::AbsorptionTensor,
    materials::variants::{ColorVariant, TensorRank},
    zoning::ZoneShape,
};
use pleochroma_cut_core::{
    material::pattern::{
        ColorForm, ColorPattern, MAX_PATTERN_ZONES, OwnColor, PatternAxis, PatternColor,
        PatternZone, TemplateId, TypicalPattern, ZoneColor, rows_carry_tensor, template,
    },
    rough_plan::colour_fit::zones::ZoneParameter,
};

/// How far a duplicated zone is shifted so both stay visible, as a fraction of the stone width.
const DUPLICATE_SHIFT: f64 = 0.15;

/// `pattern` with its size rule set to `relative`, converting the geometry at `stone_width_mm`
/// so the stone looks the same; `None` when it already has that rule or the width is unusable.
#[must_use]
pub fn with_scale_mode(
    pattern: &ColorPattern,
    relative: bool,
    stone_width_mm: f64,
) -> Option<ColorPattern> {
    if pattern.relative_to_stone == relative {
        return None;
    }
    if relative {
        pattern.to_relative(stone_width_mm)
    } else {
        pattern.to_fixed_mm(stone_width_mm)
    }
}

/// The pattern of template `id`: the current axis and size rule are kept (a Uniform template also
/// keeps the current base color).
///
/// A template's colors are one-color seeds, so on a material of `rank` above isotropic every
/// one-color zone becomes the form that rank asks of a picked color (`at_host_form`): a template
/// never makes a "Legacy: No Pleochroism" zone on a pleochroic stone.
#[must_use]
pub fn with_template(
    current: &ColorPattern,
    id: TemplateId,
    stone_width_mm: f64,
    rank: TensorRank,
) -> ColorPattern {
    let mut next = template(id, current.axis);
    if id == TemplateId::Uniform {
        next.base.color = current.base.color.clone();
    }
    let next = at_host_form(next, rank);
    with_scale_mode(&next, current.relative_to_stone, stone_width_mm).unwrap_or(next)
}

/// `pattern` with every one-color zone turned into the form a material of `rank` asks.
///
/// The colors are kept (see `ColorPattern::set_color_form`), as for a new zone. A zone that
/// already has two or three colors, or holds a variant, stays as it is. An isotropic `rank`
/// changes nothing.
fn at_host_form(mut pattern: ColorPattern, rank: TensorRank) -> ColorPattern {
    let form = host_form(rank);
    if form == ColorForm::Single {
        return pattern;
    }
    for index in 0..=pattern.zones.len() {
        let current = pattern.zone(index).and_then(|zone| form_of(&zone.color));
        if current == Some(ColorForm::Single) {
            pattern.set_color_form(index, form);
        }
    }
    pattern.with_required_version()
}

/// The typical pattern `entry` of the stone's species, built on the stone's own color `own` and
/// the color `variants` of its material.
///
/// A zone whose color the species has a variant for takes it. The current axis and size rule
/// are kept (as for a template).
#[must_use]
pub fn with_typical(
    current: &ColorPattern,
    entry: &TypicalPattern,
    own: &OwnColor,
    variants: &[ColorVariant],
    stone_width_mm: f64,
) -> ColorPattern {
    let next = (entry.build)(own, variants, current.axis);
    with_scale_mode(&next, current.relative_to_stone, stone_width_mm).unwrap_or(next)
}

/// `preset` as the pattern of the open material: the current axis and size rule are kept.
#[must_use]
pub fn with_preset(
    current: &ColorPattern,
    preset: &ColorPattern,
    stone_width_mm: f64,
) -> ColorPattern {
    let mut next = preset.clone();
    next.axis = current.axis;
    with_scale_mode(&next, current.relative_to_stone, stone_width_mm).unwrap_or(next)
}

/// One more zone of `kind`, with an unsolved color; returns the pattern and the new zone's index.
///
/// # Errors
///
/// The sentence for a pattern that already holds four zones.
pub fn add_zone(
    pattern: &ColorPattern,
    kind: ShapeKind,
    stone_width_mm: f64,
) -> Result<(ColorPattern, usize), String> {
    if pattern.zones.len() >= MAX_PATTERN_ZONES {
        return Err(ADD_ZONE_HINT.to_owned());
    }
    let mut next = pattern.clone();
    next.template = None;
    let shape = unit_shape(
        default_shape(kind),
        pattern.relative_to_stone,
        stone_width_mm,
    );
    let color = PatternColor::Single(ZoneColor::unsolved(new_zone_lch(pattern.zones.len())));
    next.zones.push(PatternZone {
        name: new_zone_name(pattern),
        shape,
        color,
    });
    let index = next.zones.len();
    Ok((next, index))
}

/// A shape written for a unit-wide stone, in the unit of a pattern that is `relative` or fixed.
fn unit_shape(shape: ZoneShape, relative: bool, stone_width_mm: f64) -> ZoneShape {
    if relative {
        shape
    } else {
        scale_shape(&shape, stone_width_mm)
    }
}

/// A copy of zone `index` right after it, shifted a little; returns the pattern and the copy's
/// index.
///
/// # Errors
///
/// The sentence for the base zone (which has nothing to copy) or a full pattern.
pub fn duplicate_zone(
    pattern: &ColorPattern,
    index: usize,
    stone_width_mm: f64,
) -> Result<(ColorPattern, usize), String> {
    if pattern.zones.len() >= MAX_PATTERN_ZONES {
        return Err(ADD_ZONE_HINT.to_owned());
    }
    let Some(original) = index.checked_sub(1).and_then(|i| pattern.zones.get(i)) else {
        return Err("The base zone cannot be copied.".to_owned());
    };
    let shift = DUPLICATE_SHIFT
        * if pattern.relative_to_stone {
            1.0
        } else {
            stone_width_mm
        };
    let mut copy = original.clone();
    copy.name = format!("{} Copy", original.name);
    copy.shape = shifted(&original.shape, shift);
    let mut next = pattern.clone();
    next.template = None;
    next.zones.insert(index, copy);
    Ok((next, index + 1))
}

/// `shape` moved by `shift` along the plane's own `x` axis (offsets of planes, axis points of rods
/// and wedges).
fn shifted(shape: &ZoneShape, shift: f64) -> ZoneShape {
    let mut out = shape.clone();
    match &mut out {
        ZoneShape::HalfSpace { offset, .. } => *offset += shift,
        ZoneShape::Slab {
            offset_min,
            offset_max,
            ..
        } => {
            *offset_min += shift;
            *offset_max += shift;
        }
        ZoneShape::CoaxialCylinder { axis_point, .. }
        | ZoneShape::CoaxialPrism { axis_point, .. }
        | ZoneShape::Sector { axis_point, .. } => axis_point.x += shift,
        ZoneShape::MeshShell { .. } => {}
    }
    out
}

/// The pattern without zone `index`; `None` for the base zone or a zone that does not exist.
#[must_use]
pub fn delete_zone(pattern: &ColorPattern, index: usize) -> Option<ColorPattern> {
    let at = index.checked_sub(1)?;
    if at >= pattern.zones.len() {
        return None;
    }
    let mut next = pattern.clone();
    next.template = None;
    next.zones.remove(at);
    Some(next)
}

/// Zone `index` moved `delta` places in the stacking order (negative: up); returns the pattern and
/// the zone's new index, or `None` when it cannot move that far.
#[must_use]
pub fn move_zone(
    pattern: &ColorPattern,
    index: usize,
    delta: i32,
) -> Option<(ColorPattern, usize)> {
    let from = index.checked_sub(1)?;
    if from >= pattern.zones.len() {
        return None;
    }
    let to = if delta < 0 {
        from.checked_sub(1)?
    } else {
        from + 1
    };
    if to >= pattern.zones.len() {
        return None;
    }
    let mut next = pattern.clone();
    next.zones.swap(from, to);
    Some((next, to + 1))
}

/// Zone `from` moved to stored index `to` in the stacking order (both 1 and up: the base never
/// moves).
///
/// Returns the pattern and the zone's new index. `None` for the base, a zone that does not exist
/// or a move to the place the zone has. It is one pattern, so the window records one undo step
/// however far the zone travels.
#[must_use]
pub fn reorder_zone(
    pattern: &ColorPattern,
    from: usize,
    to: usize,
) -> Option<(ColorPattern, usize)> {
    let (at, target) = (from.checked_sub(1)?, to.checked_sub(1)?);
    if at >= pattern.zones.len() || target >= pattern.zones.len() || at == target {
        return None;
    }
    let mut next = pattern.clone();
    let zone = next.zones.remove(at);
    next.zones.insert(target, zone);
    Some((next, to))
}

/// Zone `index` called `name` (trimmed); `None` when the name is blank, unchanged or the zone does
/// not exist.
#[must_use]
pub fn rename_zone(pattern: &ColorPattern, index: usize, name: &str) -> Option<ColorPattern> {
    let name = name.trim();
    if name.is_empty() || pattern.zone(index)?.name == name {
        return None;
    }
    let mut next = pattern.clone();
    name.clone_into(&mut next.zone_mut(index)?.name);
    Some(next)
}

/// Zone `index` with a different shape; its color stays. `None` for the base zone, a zone that
/// does not exist or the shape it already has.
#[must_use]
pub fn change_shape(
    pattern: &ColorPattern,
    index: usize,
    kind: ShapeKind,
    stone_width_mm: f64,
) -> Option<ColorPattern> {
    if index == 0 || pattern.zone(index).and_then(|zone| kind_of(&zone.shape)) == Some(kind) {
        return None;
    }
    let mut next = pattern.clone();
    next.template = None;
    next.zone_mut(index)?.shape = unit_shape(
        default_shape(kind),
        pattern.relative_to_stone,
        stone_width_mm,
    );
    Some(next)
}

/// Parameter `parameter` of zone `index` set to the stored value `value`; `None` when the zone has
/// no such parameter.
#[must_use]
pub fn with_param(
    pattern: &ColorPattern,
    index: usize,
    parameter: ZoneParameter,
    value: f64,
) -> Option<ColorPattern> {
    if index == 0 {
        return None;
    }
    let mut next = pattern.clone();
    set_param(&mut next.zone_mut(index)?.shape, parameter, value).then_some(next)
}

/// The Size slider of zone `index` set to `shown`; `None` when the zone has no Size slider.
#[must_use]
pub fn with_zone_size(pattern: &ColorPattern, index: usize, shown: f64) -> Option<ColorPattern> {
    if index == 0 {
        return None;
    }
    let shape = with_size(
        &pattern.zone(index)?.shape,
        shown,
        pattern.relative_to_stone,
    )?;
    let mut next = pattern.clone();
    next.zone_mut(index)?.shape = shape;
    Some(next)
}

/// Zone `index` turned into a picked color of `form` (its colors are kept, see
/// `ColorPattern::set_color_form`); `None` when it already has that form, holds a variant or does
/// not exist.
#[must_use]
pub fn with_color_form(
    pattern: &ColorPattern,
    index: usize,
    form: ColorForm,
) -> Option<ColorPattern> {
    if form_of(&pattern.zone(index)?.color)? == form {
        return None;
    }
    let mut next = pattern.clone();
    next.set_color_form(index, form)
        .then(|| next.with_required_version())
}

/// Zone `index` turned into a copy of `variant`: a snapshot of its per-millimeter rows, so the
/// pattern renders without the variant library. `None` when the zone already is that copy.
#[must_use]
pub fn with_variant(
    pattern: &ColorPattern,
    index: usize,
    variant: &ColorVariant,
) -> Option<ColorPattern> {
    let color = PatternColor::from_variant(variant);
    if pattern.zone(index)?.color == color {
        return None;
    }
    let mut next = pattern.clone();
    next.zone_mut(index)?.color = color;
    Some(next.with_required_version())
}

/// Zone `index` with its variant turned into a picked color of the same rank.
///
/// The color keeps the variant's band rows (`lch_of` seeds the sliders). A variant the rows
/// cannot carry becomes a color of its per-direction `[L*, C*, h]` (`axes_of`) with no rows
/// yet, which the window then solves (see `PatternColor::to_custom`).
///
/// A one-color variant (a colorless one, say) on a pleochroic host `rank` becomes the host's own
/// form with that color in every slot, never a legacy one-color zone: the zone keeps its look and
/// gains the host's pleochroism to edit. `None` when the zone holds a picked color already or does
/// not exist.
#[must_use]
pub fn with_custom_color(
    pattern: &ColorPattern,
    index: usize,
    rank: TensorRank,
    lch_of: impl Fn(&[[f32; 3]]) -> [f64; 3],
    axes_of: impl Fn(&AbsorptionTensor) -> Vec<[f64; 3]>,
) -> Option<ColorPattern> {
    let zone = pattern.zone(index)?;
    if zone.color.is_custom() {
        return None;
    }
    let color = zone.color.to_custom(lch_of, axes_of);
    let mut next = pattern.clone();
    next.zone_mut(index)?.color = color;
    if form_of(&next.zone(index)?.color) == Some(ColorForm::Single) {
        next.set_color_form(index, host_form(rank));
    }
    Some(next.with_required_version())
}

/// Whether turning zone `index`'s variant into a picked color has to solve its bands again,
/// because the rows cannot carry them (`with_custom_color`).
#[must_use]
pub fn custom_color_resolves(pattern: &ColorPattern, index: usize) -> bool {
    matches!(
        pattern.zone(index).map(|zone| &zone.color),
        Some(PatternColor::Variant { absorption, .. })
            if !rows_carry_tensor(&absorption.to_tensor())
    )
}

/// The pattern with `axis`; `None` when it is the axis it has.
#[must_use]
pub fn with_axis(pattern: &ColorPattern, axis: PatternAxis) -> Option<ColorPattern> {
    (pattern.axis != axis).then(|| ColorPattern {
        axis,
        ..pattern.clone()
    })
}

/// The pattern after the axis menu's Custom entry.
///
/// A pattern that follows the Crystal Axis gets the fixed table-normal axis (the Tilt and
/// Turn sliders only act on a fixed axis); `None` when the axis is fixed or imported already.
#[must_use]
pub fn with_custom_axis(pattern: &ColorPattern) -> Option<ColorPattern> {
    if pattern.axis.follows_crystal_axis() {
        with_axis(pattern, PatternAxis::TABLE_NORMAL)
    } else {
        None
    }
}

/// The pattern with the stored boundary softness `softness`; `None` when it is the softness it
/// has.
#[must_use]
pub fn with_softness(pattern: &ColorPattern, softness: f32) -> Option<ColorPattern> {
    ((pattern.softness - softness).abs() > f32::EPSILON).then(|| ColorPattern {
        softness,
        ..pattern.clone()
    })
}

#[cfg(test)]
mod tests;
