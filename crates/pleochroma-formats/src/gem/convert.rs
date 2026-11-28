//! [`gem_to_asc_schedule`]: a decoded `.gem` design as `.asc` cutting instructions.

use super::model::{GemDesign, GemFacet};
use crate::asc::{AscLineEnding, AscParseError, AscSchedule, AscTier, one_line};
use std::collections::HashMap;

/// The refractive index (quartz) used when the file's is missing, not finite or not
/// above 1, which [`crate::asc::parse_asc`] would reject. Mirrors the `.gcs`
/// converter's default.
const DEFAULT_REFRACTIVE_INDEX: f64 = 1.54;

/// The gear used when the file's tooth count is zero or beyond
/// [`AscParseError::MAX_GEAR_TEETH`]. Mirrors the `.gcs` converter's default.
const DEFAULT_GEAR: i32 = 96;

/// The symmetry order used when the file's is zero, negative or beyond
/// [`AscParseError::MAX_GEAR_TEETH`]. Mirrors the `.gcs` converter's default.
const DEFAULT_SYMMETRY: u32 = 1;

/// A tooth position within this distance of a whole tooth is written as that
/// whole tooth; anything further off is a fractional ("cheater") position.
const WHOLE_TOOTH_EPS: f64 = 1e-3;

/// Facets of one tier number whose angles (degrees) or distances differ by more than
/// this, or whose angle signs differ, are split into separate tiers.
const SAME_TIER_EPS: f64 = 1e-9;

/// Rounds a raw tooth position for an `.asc` index list: to the nearest whole tooth
/// when within `1e-3` of one, otherwise to 2 decimals. A result of 0 reads as
/// `teeth`, as `.asc` files write tooth 0.
pub fn snap_index(raw: f64, teeth: f64) -> f64 {
    let whole = raw.round();
    let snapped = if (raw - whole).abs() <= WHOLE_TOOTH_EPS {
        whole
    } else {
        (raw * 100.0).round() / 100.0
    };
    if snapped == 0.0 && teeth > 0.0 {
        teeth
    } else {
        snapped
    }
}

/// Converts a decoded `.gem` design into `.asc` cutting instructions.
///
/// Facets are grouped by tier number in order of first appearance, one [`AscTier`]
/// per tier. A tier number whose facets disagree on angle or distance is split into
/// one [`AscTier`] per distinct plane setting, in file order, so no facet's geometry
/// is lost. Per tier:
///
/// - `angle_deg` from [`GemFacet::angle_deg`] (culet: sign-negative zero);
/// - `mast` = [`GemFacet::distance`];
/// - `indices` from [`GemFacet::index`], rounded as [`snap_index`] does;
/// - `name` from the facet(s) carrying a name (several distinct names join with
///   `/`, consecutive repeats collapsed), `index_names` = each named facet's
///   position within the tier;
/// - `notes` = the first non-empty instructions of the tier.
///
/// The signed gear goes to `gear_teeth`, the gear offset to
/// `gear_reference_angle`, non-empty headings to `headers` and non-empty footnotes
/// to `footnotes`; `gemcad_version` is `"5.0"`. A preform section is not
/// converted; a warning records that it was present.
///
/// Headings, footnotes and instructions are collapsed onto one line (a `.gem` string
/// may hold any line break).
///
/// The schedule parses back through [`crate::asc::parse_asc`] once written, as long as the
/// design has a facet: a gear of zero teeth or beyond [`AscParseError::MAX_GEAR_TEETH`]
/// becomes 96, a symmetry order of zero or less, or beyond the same bound, becomes 1, a
/// refractive index that is missing, not finite or not above 1 becomes 1.54, a gear
/// offset that is not finite becomes 0, and a tier angle, mast or index that is not
/// finite becomes 0 (an index: tooth 0, written as the gear's tooth count). Each
/// substitution is named in `warnings`, and the tier indices are computed with the
/// substituted gear. A design without facets converts to a schedule without tiers, which
/// `parse_asc` rejects; a warning says so.
#[must_use]
pub fn gem_to_asc_schedule(design: &GemDesign) -> AscSchedule {
    let mut warnings = Vec::new();
    let header = checked_header(design, &mut warnings);
    let mut tiers: Vec<AscTier> = group_tiers(&design.facets)
        .iter()
        .map(|group| build_tier(&design.facets, &header, group))
        .collect();
    for (k, tier) in tiers.iter_mut().enumerate() {
        for field in tier.replace_non_finite(f64::from(header.gear.unsigned_abs())) {
            warnings.push(format!(
                "tier #{k} ({}): the {field} is not finite; 0 assumed",
                tier.name
            ));
        }
    }
    if tiers.is_empty() {
        warnings.push(
            "the .gem file has no facets; the schedule has no tiers, so it cannot be read back"
                .to_string(),
        );
    }
    if let Some(preform) = &design.preform {
        warnings.push(format!(
            "the .gem file embeds a preform design with {} facet(s); it is not part of these \
             cutting instructions",
            preform.facets.len()
        ));
    }
    AscSchedule {
        gemcad_version: "5.0".to_string(),
        gear_teeth: header.gear,
        gear_reference_angle: header.offset,
        symmetry_order: header.symmetry,
        mirror: design.mirror,
        refractive_index: header.refractive_index,
        headers: one_line_non_empty(&design.headings),
        footnotes: one_line_non_empty(&design.footnotes),
        tiers,
        warnings,
        line_ending: AscLineEnding::default(),
    }
}

/// The trailer values of a design after the substitutions
/// [`gem_to_asc_schedule`] makes so that `.asc` text parses.
struct CheckedHeader {
    gear: i32,
    offset: f64,
    symmetry: u32,
    refractive_index: f64,
}

/// `design`'s trailer values, each replaced by its default (and a line pushed onto
/// `warnings`) when [`crate::asc::parse_asc`] would reject it.
fn checked_header(design: &GemDesign, warnings: &mut Vec<String>) -> CheckedHeader {
    let gear = if design.gear != 0 && design.gear.unsigned_abs() <= AscParseError::MAX_GEAR_TEETH {
        design.gear
    } else {
        warnings.push(format!(
            "the .gem file states a gear of {} teeth, outside 1..={}; {DEFAULT_GEAR} teeth assumed",
            design.gear,
            AscParseError::MAX_GEAR_TEETH
        ));
        DEFAULT_GEAR
    };
    let offset = if design.gear_offset.is_finite() {
        design.gear_offset
    } else {
        warnings.push("the .gem file's gear offset is not finite; 0 assumed".to_string());
        0.0
    };
    let symmetry = match u32::try_from(design.symmetry) {
        Ok(order) if (1..=AscParseError::MAX_GEAR_TEETH).contains(&order) => order,
        _ => {
            warnings.push(format!(
                "the .gem file states a symmetry order of {}, outside 1..={}; \
                 {DEFAULT_SYMMETRY} assumed",
                design.symmetry,
                AscParseError::MAX_GEAR_TEETH
            ));
            DEFAULT_SYMMETRY
        }
    };
    let ri = design.refractive_index;
    let refractive_index = if ri.is_finite() && ri > 1.0 {
        ri
    } else {
        warnings.push(format!(
            "the .gem file states a refractive index of {ri}, not above 1; \
             {DEFAULT_REFRACTIVE_INDEX} assumed"
        ));
        DEFAULT_REFRACTIVE_INDEX
    };
    CheckedHeader {
        gear,
        offset,
        symmetry,
        refractive_index,
    }
}

/// The strings of `slots` that are not empty, each on one line, in order.
fn one_line_non_empty(slots: &[String]) -> Vec<String> {
    slots
        .iter()
        .map(|s| one_line(s))
        .filter(|s| !s.is_empty())
        .collect()
}

/// A facet's plane setting: its signed angle and its distance from the centre.
#[derive(Clone, Copy)]
struct Setting {
    angle: f64,
    distance: f64,
}

impl Setting {
    fn of(facet: &GemFacet) -> Self {
        Self {
            angle: facet.angle_deg(),
            distance: facet.distance(),
        }
    }

    /// `true` when `self` and `other` describe the same plane setting (angle and
    /// distance).
    fn matches(self, other: Self) -> bool {
        (self.angle - other.angle).abs() <= SAME_TIER_EPS
            && self.angle.is_sign_negative() == other.angle.is_sign_negative()
            && (self.distance - other.distance).abs() <= SAME_TIER_EPS
    }
}

/// Facet positions grouped by tier number (and plane setting), in order of first
/// appearance. The groups of one tier number are found through a map from the number,
/// each facet's setting is computed once, and a facet joins the first group of its tier
/// number whose first facet has the same setting.
fn group_tiers(facets: &[GemFacet]) -> Vec<Vec<usize>> {
    let settings: Vec<Setting> = facets.iter().map(Setting::of).collect();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut groups_of_tier: HashMap<i32, Vec<usize>> = HashMap::new();
    for (k, facet) in facets.iter().enumerate() {
        let of_this_tier = groups_of_tier.entry(facet.tier).or_default();
        let existing = of_this_tier
            .iter()
            .copied()
            .find(|&g| settings[groups[g][0]].matches(settings[k]));
        if let Some(g) = existing {
            groups[g].push(k);
        } else {
            of_this_tier.push(groups.len());
            groups.push(vec![k]);
        }
    }
    groups
}

/// Builds one [`AscTier`] from the facets at `group` (positions into `facets`,
/// never empty), indexing them on `header`'s gear and offset.
fn build_tier(facets: &[GemFacet], header: &CheckedHeader, group: &[usize]) -> AscTier {
    let first = &facets[group[0]];
    let teeth = f64::from(header.gear.unsigned_abs());
    let mut name_parts: Vec<&str> = Vec::new();
    let mut index_names = Vec::new();
    let mut notes = String::new();
    let mut indices = Vec::with_capacity(group.len());
    for (position, &k) in group.iter().enumerate() {
        let facet = &facets[k];
        indices.push(snap_index(facet.index(header.gear, header.offset), teeth));
        if let Some(name) = &facet.name {
            index_names.push((position, name.clone()));
            if name_parts.last() != Some(&name.as_str()) {
                name_parts.push(name);
            }
        }
        if notes.is_empty() {
            notes = one_line(&facet.instructions);
        }
    }
    AscTier {
        angle_deg: first.angle_deg(),
        mast: first.distance(),
        name: name_parts.join("/"),
        indices,
        index_names,
        notes,
    }
}
