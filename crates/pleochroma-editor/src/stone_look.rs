//! The Stone tab's look rules the browser's Stone tab calls.
//!
//! The tab's render-physics controls (Inclusions, Play-of-Color, abraded edges) edit the
//! design's [`StoneRenderEffects`]. [`effects_edit`] is the one undoable edit those controls
//! commit: one `Edit::SetRenderEffects` for all three groups together, and no edit when the
//! design already holds exactly those effects.
//!
//! The Girdle & Edges and Clarity cards' rules are here too: [`with_haze`],
//! [`with_frosted_girdle`] and [`with_edge_rounding`] are the design's effects after one of
//! those controls moved ([`EDGE_ROUNDING_RANGE`] is the rounding slider's range),
//! [`reset_edit`] is "Reset This Tab" (the defaults as one undoable edit, or none when the
//! design already has them), and [`look_events`] names the tutorial events a committed change
//! raises. The browser's Stone tab calls these rules instead of keeping its own copy.
//!
//! The tab's SIZE section edits the design's one girdle width. [`width_edit`] is its
//! undoable edit (one `Edit::SetGirdleDiameterMm`, or none when the typed text is already
//! the design's width); [`design_width_text`] is the design's own width as the section
//! reads it, [`design_gravity_text`] and [`yield_edit`] are the same for the Preform tab's
//! two yield fields, and [`width_status`] the sentence under the field comparing what is typed
//! with what is saved. None of them reads a clock, a file or a thread, so they run the same
//! on wasm32.

use pleochroma::render_setup::inclusion_scale;
use pleochroma_cut_core::{
    Design, Edit, StoneRenderEffects, design::render_effects::MAX_EDGE_ROUNDING_RADIUS,
};

use crate::{guide::viewing_events, material::parse_yield_form};

/// The edge-rounding slider's range, in model units (the furnace-verified ceiling).
pub const EDGE_ROUNDING_RANGE: (f64, f64) = (0.0, MAX_EDGE_ROUNDING_RADIUS);

/// `value` rounded to six decimals, the precision
/// [`StoneRenderEffects::from_render_values`] writes and a design file stores, so a value
/// read back from the design compares equal to the one the control set.
fn round6(value: f64) -> f64 {
    (value * 1e6).round() / 1e6
}

/// `effects` with the inclusion haze set from the slider's `position`.
///
/// The position runs `0.0..=1.0` (finer at the clean end; a position outside the range is
/// clamped and a non-number is the clean end): the coefficient is
/// `inclusion_scale::position_to_sigma_s(position)`, rounded to six decimals.
#[must_use]
pub fn with_haze(effects: StoneRenderEffects, position: f32) -> StoneRenderEffects {
    let position = if position.is_finite() {
        position.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let sigma_s = inclusion_scale::position_to_sigma_s(position);
    StoneRenderEffects {
        inclusion_sigma_s: round6(f64::from(sigma_s)),
        ..effects
    }
}

/// `effects` with the frosted (ground, matt) girdle switched `on` or off.
#[must_use]
pub const fn with_frosted_girdle(effects: StoneRenderEffects, on: bool) -> StoneRenderEffects {
    StoneRenderEffects {
        girdle_frosted: on,
        ..effects
    }
}

/// `effects` with the facet-edge rounding radius set to `radius`, clamped to
/// [`EDGE_ROUNDING_RANGE`] (a non-number is off) and rounded to six decimals.
#[must_use]
pub fn with_edge_rounding(effects: StoneRenderEffects, radius: f64) -> StoneRenderEffects {
    let radius = if radius.is_finite() {
        radius.clamp(EDGE_ROUNDING_RANGE.0, EDGE_ROUNDING_RANGE.1)
    } else {
        0.0
    };
    StoneRenderEffects {
        edge_rounding_radius: round6(radius),
        ..effects
    }
}

/// The lesson events the change from `before` to `after` raises.
///
/// They are the desktop Stone tab's order: the inclusion haze (`STONE_HAZE_CHANGED`), the
/// frosted girdle (`STONE_GIRDLE_FROSTED_CHANGED`) and the edge rounding
/// (`STONE_EDGE_ROUNDING_CHANGED`), each compared by `to_bits` (the bool by value). Empty
/// when nothing changed.
#[must_use]
pub fn look_events(before: &StoneRenderEffects, after: &StoneRenderEffects) -> Vec<&'static str> {
    let mut events = Vec::new();
    if before.inclusion_sigma_s.to_bits() != after.inclusion_sigma_s.to_bits() {
        events.push(viewing_events::STONE_HAZE_CHANGED);
    }
    if before.girdle_frosted != after.girdle_frosted {
        events.push(viewing_events::STONE_GIRDLE_FROSTED_CHANGED);
    }
    if before.edge_rounding_radius.to_bits() != after.edge_rounding_radius.to_bits() {
        events.push(viewing_events::STONE_EDGE_ROUNDING_CHANGED);
    }
    events
}

/// The undoable edit that sets `design`'s render effects to `effects`, or `None` when they
/// already are exactly that.
///
/// An unchanged control therefore writes no history entry. The effects are sanitised first,
/// so out-of-range control values settle on what the design stores.
#[must_use]
pub fn effects_edit(design: &Design, effects: StoneRenderEffects) -> Option<Edit> {
    let effects = effects.sanitised();
    (design.render_effects != effects).then_some(Edit::SetRenderEffects { effects })
}

/// The undoable edit "Reset This Tab" makes.
///
/// Every stone effect goes back to the defaults as one `Edit::SetRenderEffects`, or `None`
/// when the design's effects already are the defaults (nothing to undo). It never touches the
/// design's material, color or width.
#[must_use]
pub fn reset_edit(design: &Design) -> Option<Edit> {
    effects_edit(design, StoneRenderEffects::default())
}

/// The undoable edit the Stone tab's Girdle Width field makes for `text`.
///
/// One `Edit::SetGirdleDiameterMm`, or `None` when the typed value already is the design's
/// width (`design.girdle_diameter_mm`, compared by `to_bits`). The text the field shows for
/// the design's own width is no edit, so visiting the field never rounds the width.
///
/// The text is read like the Preform tab's Yield form ([`parse_yield_form`]): arithmetic
/// such as `6.5+0.25` is allowed, a blank field clears the width
/// (`Edit::SetGirdleDiameterMm { girdle_diameter_mm: None }`), and a non-positive or
/// unreadable value is refused.
///
/// # Errors
///
/// The message of [`parse_yield_form`] for a value that is not a positive, finite number or
/// cannot be calculated.
pub fn width_edit(design: &Design, text: &str) -> Result<Option<Edit>, String> {
    if text.trim() == design_width_text(design.girdle_diameter_mm) {
        return Ok(None);
    }
    let (girdle_diameter_mm, _) = parse_yield_form(text, "", &design.material)?;
    if girdle_diameter_mm.map(f64::to_bits) == design.girdle_diameter_mm.map(f64::to_bits) {
        return Ok(None);
    }
    Ok(Some(Edit::SetGirdleDiameterMm { girdle_diameter_mm }))
}

/// The design's own girdle width as the Stone tab's SIZE section reads it: `"{mm:.4}"`, or
/// `""` when the design has no width.
///
/// The SIZE section's status sentence reads this text, never the scratch text the field
/// shares with the Preform tab's Girdle Width field, which can hold an unapplied value.
#[must_use]
pub fn design_width_text(mm: Option<f64>) -> String {
    mm.map_or_else(String::new, |mm| format!("{mm:.4}"))
}

/// The specific gravity override as its field shows it, "" for none.
#[must_use]
pub fn design_gravity_text(override_value: Option<f64>) -> String {
    override_value.map_or_else(String::new, |gravity| format!("{gravity:.4}"))
}

/// The edit that the two yield fields stand for: only what was typed.
///
/// `None` when both fields show what the design has. Two edits are one `Edit::Batch`, the
/// width first.
///
/// # Errors
///
/// The message of [`parse_yield_form`].
pub fn yield_edit(design: &Design, girdle: &str, gravity: &str) -> Result<Option<Edit>, String> {
    let width = width_edit(design, girdle)?;
    let shown = design_gravity_text(design.material.specific_gravity_override);
    let material = if gravity.trim() == shown {
        None
    } else {
        let (_, material) = parse_yield_form("", gravity, &design.material)?;
        (material != design.material).then(|| Edit::SetMaterial {
            material: Box::new(material),
        })
    };
    Ok(match (width, material) {
        (Some(width), Some(material)) => Some(Edit::Batch(vec![width, material])),
        (width, material) => width.or(material),
    })
}

/// The sentence under the Stone tab's Girdle Width field, for the typed scratch text `typed`
/// and the design's own width text `design_text` ([`design_width_text`]).
///
/// * "Not applied yet: press Enter or leave the field." while the two texts differ and
///   one is empty or their numbers differ (a non-number counts as 0, as the desktop Slint
///   expression's `to-float` does);
/// * "Not set in the design: colors are shown for 7 mm. Type a width to set it." when the
///   design has no width;
/// * `Saved in the design: {design_text} mm. A larger stone looks deeper in color.`
///   otherwise.
///
/// Two texts that read as the same number are the same width, so `"7"` against `"7.0000"`
/// reads as saved.
#[must_use]
pub fn width_status(typed: &str, design_text: &str) -> String {
    if typed != design_text
        && (typed.is_empty()
            || design_text.is_empty()
            || number_or_zero(typed) != number_or_zero(design_text))
    {
        return "Not applied yet: press Enter or leave the field.".to_owned();
    }
    if design_text.is_empty() {
        return "Not set in the design: colors are shown for 7 mm. Type a width to set it."
            .to_owned();
    }
    format!("Saved in the design: {design_text} mm. A larger stone looks deeper in color.")
}

/// The number `text` reads as, counting a non-number as 0 (as Slint's `to-float` does).
fn number_or_zero(text: &str) -> f64 {
    text.trim().parse::<f64>().unwrap_or(0.0)
}

#[cfg(test)]
mod tests;
