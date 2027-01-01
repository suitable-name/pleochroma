//! The design edits of a stone's color pattern, and the check that the stone is still the one
//! an edit was prepared for. Re-exported by [`super::stone`]; every front end uses these.

use super::stone::{MATERIAL_CHANGED_HINT, MATERIAL_UNKNOWN_HINT, STONE_CHANGED_HINT};
use crate::{
    crystal_axis::with_geometry_preset, lch_color::stone_width_mm,
    material_lookup::design_stone_material, stone_look::effects_edit,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    AxisPreset, Design, Edit,
    material::{
        MaterialSelection,
        pattern::{ColorPattern, apply_color_pattern, wants_axis_through_table},
    },
};

/// The material `design`'s stone traces at its girdle width, before orientation; `None` when
/// nothing resolves.
#[must_use]
pub fn design_traced_material(design: &Design, custom: &[GemMaterial]) -> Option<GemMaterial> {
    let stone = design_stone_material(design, custom).ok()?;
    Some(stone.rendered(design.girdle_diameter_mm.unwrap_or(0.0)))
}

/// The edit that puts `pattern` on `design`'s stone, or removes its override for `None`.
///
/// It is `Edit::SetMaterial` with the design's own material selection carrying the pattern. It
/// is `None` when the design already holds it (no edit, no undo step).
#[must_use]
pub fn stone_pattern_edit(design: &Design, pattern: Option<ColorPattern>) -> Option<Edit> {
    let next = design.material.clone().with_color_pattern(pattern);
    (next != design.material).then_some(Edit::SetMaterial {
        material: Box::new(next),
    })
}

/// [`stone_pattern_edit`] after validating `pattern` on `material` at `width_mm`.
///
/// The validation is `apply_color_pattern`, as the Color Pattern window's Done and a typical
/// chip store it.
///
/// # Errors
///
/// The pattern's sentence when its colors or geometry cannot render on `material` at
/// `width_mm`.
pub fn stone_pattern_apply_edit(
    design: &Design,
    material: &GemMaterial,
    pattern: Option<ColorPattern>,
    width_mm: f64,
) -> Result<Option<Edit>, String> {
    if let Some(pattern) = &pattern {
        apply_color_pattern(material.clone(), pattern, width_mm)
            .map_err(|error| error.to_string())?;
    }
    Ok(stone_pattern_edit(design, pattern))
}

/// The edit of a species' typical zoning: the pattern on the stone and, for a Watermelon, the
/// Crystal Axis through the table.
///
/// Both are one history step, or nothing: a refused axis leaves the pattern off too. `None`
/// when the design already holds both.
///
/// # Errors
///
/// The sentence for an unresolved material, a pattern that cannot render on it, or an axis
/// that cannot be set.
pub fn typical_pattern_edit(
    design: &Design,
    custom: &[GemMaterial],
    pattern: ColorPattern,
) -> Result<Option<Edit>, String> {
    let material =
        design_traced_material(design, custom).ok_or_else(|| MATERIAL_UNKNOWN_HINT.to_owned())?;
    let through_table = wants_axis_through_table(&pattern);
    let width = stone_width_mm(design.girdle_diameter_mm);
    let stored = stone_pattern_apply_edit(design, &material, Some(pattern), width)?;
    if !through_table {
        return Ok(stored);
    }
    let effects = with_geometry_preset(
        &design.render_effects,
        &material,
        AxisPreset::ThroughTheTable,
        None,
    )
    .map_err(|error| error.message().to_owned())?;
    Ok(match (stored, effects_edit(design, effects)) {
        (Some(pattern), Some(axis)) => Some(Edit::Batch(vec![pattern, axis])),
        (pattern, axis) => pattern.or(axis),
    })
}

/// The open design's stone as a pattern edit was prepared for it.
#[derive(Debug, Clone, PartialEq)]
pub struct StoneSource {
    /// Which opened design it is (the front end's design epoch).
    pub epoch: u64,
    /// The design's material selection.
    pub selection: MaterialSelection,
    /// The material the stone resolved to, colors included.
    pub traced: GemMaterial,
    /// The girdle width the pattern resolves at, millimeters.
    pub width_mm: f64,
}

/// The stone of `design` as it is now; `None` when its material does not resolve.
#[must_use]
pub fn stone_source(
    design: &Design,
    custom: &[GemMaterial],
    epoch: u64,
) -> Option<StoneSource> {
    Some(StoneSource {
        epoch,
        selection: design.material.clone(),
        traced: design_traced_material(design, custom)?,
        width_mm: stone_width_mm(design.girdle_diameter_mm),
    })
}

/// Why an edit prepared for `before` may not be applied to the stone `now`, or `None`.
///
/// The same document, the same material selection, the same traced material and the same width.
/// Edits that change none of these leave a prepared pattern valid.
#[must_use]
pub fn stone_source_refusal(
    before: &StoneSource,
    now: Option<&StoneSource>,
) -> Option<&'static str> {
    let Some(now) = now else {
        return Some(MATERIAL_UNKNOWN_HINT);
    };
    let same_stone = before.epoch == now.epoch
        && before.selection == now.selection
        && before.width_mm.to_bits() == now.width_mm.to_bits();
    if !same_stone {
        return Some(STONE_CHANGED_HINT);
    }
    (before.traced != now.traced).then_some(MATERIAL_CHANGED_HINT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{
        ConstraintTier, PreformSpec, ScheduleMeta,
        material::pattern::{PatternAxis, PatternColor, TemplateId, ZoneColor, template},
    };

    fn design() -> Design {
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 4.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.material.name = Some("Sapphire".to_owned());
        design.girdle_diameter_mm = Some(9.0);
        design
    }

    fn solved_pattern() -> ColorPattern {
        let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        let color = |lch| PatternColor::Single(ZoneColor::solved(lch, vec![[600.0, 40.0, 0.5]]));
        pattern.base.color = color([55.0, 35.0, 140.0]);
        pattern.zones[0].color = color([60.0, 35.0, 0.0]);
        pattern
    }

    #[test]
    fn an_angle_edit_keeps_a_prepared_pattern_and_a_new_material_does_not() {
        let design = design();
        let before = stone_source(&design, &[], 1).expect("the stone resolves");
        let refusal = |change: &dyn Fn(&mut Design), custom: &[GemMaterial], epoch| {
            let mut next = design.clone();
            change(&mut next);
            stone_source_refusal(&before, stone_source(&next, custom, epoch).as_ref())
        };
        assert_eq!(refusal(&|d| d.tiers[0].angle_deg += 1.0, &[], 1), None);
        assert_eq!(refusal(&|d| d.meta.headers.push("Title".to_owned()), &[], 1), None);
        assert_eq!(
            refusal(&|d| d.material.name = Some("Ruby".to_owned()), &[], 1),
            Some(STONE_CHANGED_HINT)
        );
        assert_eq!(
            refusal(&|d| d.girdle_diameter_mm = Some(9.5), &[], 1),
            Some(STONE_CHANGED_HINT)
        );
        assert_eq!(
            refusal(
                &|d| d.material = d.material.clone().with_color_pattern(Some(solved_pattern())),
                &[],
                1
            ),
            Some(STONE_CHANGED_HINT)
        );
        assert_eq!(refusal(&|_| {}, &[], 2), Some(STONE_CHANGED_HINT));
        assert_eq!(
            refusal(&|d| d.material.name = Some("Nobody".to_owned()), &[], 1),
            Some(MATERIAL_UNKNOWN_HINT)
        );
        let other = GemMaterial::new_custom("Sapphire", 1.77, 0.018, -0.008, [0.3, 0.2, 0.1]);
        assert_eq!(
            refusal(&|_| {}, std::slice::from_ref(&other), 1),
            Some(MATERIAL_CHANGED_HINT)
        );
    }
}
