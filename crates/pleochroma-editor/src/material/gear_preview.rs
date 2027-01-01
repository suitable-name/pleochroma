//! The rows of the gear-remap confirmation: what every tier's positions become on a new gear.

use pleochroma_cut_core::{Design, Edit, RemapRounding};

use crate::tier_label::{shown_concave_name, shown_tier_names};

/// One row of the gear-remap confirmation panel -- see [`gear_remap_preview`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GearRemapPreviewRow {
    /// The name the tier table shows for the tier.
    pub name: String,
    /// The tier's current index list, `", "`-joined.
    pub old_indices: String,
    /// The index list confirming the remap would write, `", "`-joined.
    pub new_indices: String,
    /// Whether some position's ideal new value is not a whole tooth.
    pub non_integral: bool,
}

/// A real dry run of [`Edit::RemapIndices`] against a scratch clone of `design`
/// (never `design` itself), turned into the [`GearRemapPreviewRow`]s the gear-remap
/// confirmation panel shows.
///
/// One row per flat tier, then one per concave tier, both in stored order.
///
/// `new_indices` comes from a real `apply_edit` call
/// (staying byte-identical to what confirming would actually write), while
/// `non_integral` is decided in whole teeth from the unreduced ratio ([`remap_non_integral`]), so
/// it flags a tier whose ideal new position is not a whole tooth regardless of which `rounding`
/// this preview uses.
///
/// # Errors
///
/// The refusal sentence of [`Design::apply_edit`] when it refuses the remap: a `from_gear`
/// other than the design's own, a `to_gear` of zero, or a concave tier that would not fit the
/// new gear. An empty preview then never has to stand for a refusal.
pub fn gear_remap_preview(
    design: &Design,
    from_gear: i32,
    to_gear: i32,
    rounding: RemapRounding,
) -> Result<Vec<GearRemapPreviewRow>, String> {
    let mut remapped = design.clone();
    if let Err(error) = remapped.apply_edit(Edit::RemapIndices {
        from_gear,
        to_gear,
        rounding,
    }) {
        return Err(error.to_string());
    }

    let names = shown_tier_names(design);
    let flat = design
        .tiers
        .iter()
        .zip(&remapped.tiers)
        .zip(&names)
        .map(|((before, after), name)| {
            preview_row(name, &before.indices, &after.indices, from_gear, to_gear)
        });
    let concave = design
        .concave_tiers
        .iter()
        .zip(&remapped.concave_tiers)
        .enumerate()
        .map(|(index, (before, after))| {
            let name = shown_concave_name(design, index);
            preview_row(&name, &before.indices, &after.indices, from_gear, to_gear)
        });
    Ok(flat.chain(concave).collect())
}

/// Index positions as the preview shows them, `", "`-joined.
fn positions_text(positions: &[f64]) -> String {
    positions
        .iter()
        .map(f64::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// One row of the preview: a tier's positions now and after the remap.
fn preview_row(
    name: &str,
    before: &[f64],
    after: &[f64],
    from_gear: i32,
    to_gear: i32,
) -> GearRemapPreviewRow {
    GearRemapPreviewRow {
        name: name.to_string(),
        old_indices: positions_text(before),
        new_indices: positions_text(after),
        non_integral: before
            .iter()
            .any(|&position| remap_non_integral(position, from_gear, to_gear)),
    }
}

/// Whether `index` on a `from_gear`-tooth wheel lands off a whole tooth on a `to_gear`-tooth
/// wheel, decided in whole teeth.
///
/// A whole position keeps its ideal value `index × |to| / |from|`, whole when `|from|` divides
/// `index × |to|`; the magnitude-only ratio is the one `Edit::RemapIndices` applies, so the two
/// agree for a negative tooth count. A `from_gear` of zero is the ratio 1 that `remap_ratio`
/// gives, which keeps every whole position whole. A fractional or non-finite position is never
/// a whole tooth.
fn remap_non_integral(index: f64, from_gear: i32, to_gear: i32) -> bool {
    if !index.is_finite() || index.fract() != 0.0 {
        return true;
    }
    let from_abs = i64::from(from_gear.unsigned_abs());
    if from_abs == 0 {
        return false;
    }
    let to_abs = i64::from(to_gear.unsigned_abs());
    let teeth = i64::from(pleochroma::cast::f64_to_i32(index));
    (teeth * to_abs).rem_euclid(from_abs) != 0
}
