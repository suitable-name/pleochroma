//! Small per-tier text/formatting helpers.
//!
//! The pieces [`super::rows`]'s row builders share, plus the helpers other editor actions
//! call directly (multi-select, the symmetry-preview and meet-name-resolution checks, and the
//! Tier form's fields of one row, [`tier_form_fields`]).

use super::{
    IndexChip, TierRow,
    rows::{full_precision, tidy_text},
};
use pleochroma::geometry::meet_solver::{
    Block, MeetConstraint, MeetNameResolver, TokenResolution, classify_blocks,
};
use pleochroma_cut_core::{ConstraintTier, Design, OrbitUnit, TierTarget, is_horizontal_angle};

/// Splits a tier's [`MeetConstraint`] AND its [`TierTarget`] (if any) into the
/// `(constraint_kind, constraint_text)` pair [`TierRow`] carries and the
/// tier-edit form round-trips through its `LineEdit` -- the inverse of
/// `super::loading::parse_tier_form`'s constraint parsing and
/// `super::loading::parse_tier_target`'s target parsing, combined.
///
/// `target` wins whenever it is `Some`. A target-bearing tier stores a `ScaleReference(0.0)`
/// placeholder as its constraint, so reading the constraint would show a meaningless "0".
/// A center point is kind `6` with no text; a share is kind `4` or `5` with a text ending in `%`.
pub(super) fn constraint_kind_and_text(
    constraint: &MeetConstraint,
    target: Option<TierTarget>,
) -> (i32, String) {
    if let Some(target) = target {
        return match target {
            TierTarget::DepthMm(mm) => (3, tidy_text(mm)),
            TierTarget::GirdleThicknessMm(mm) => (4, tidy_text(mm)),
            TierTarget::TableWidthMm(mm) => (5, tidy_text(mm)),
            // A share prints as a percentage (`0.07 * 100.0` is `7.000000000000001`;
            // `tidy_text` drops that noise), which the form reads back through its `%`.
            TierTarget::GirdleThicknessRatio(ratio) => {
                (4, format!("{}%", tidy_text(ratio * 100.0)))
            }
            TierTarget::TableWidthRatio(ratio) => (5, format!("{}%", tidy_text(ratio * 100.0))),
            TierTarget::CenterPoint => (6, String::new()),
        };
    }
    match constraint {
        MeetConstraint::MeetExisting => (0, String::new()),
        MeetConstraint::MeetNamed(names) => (1, names.join(", ")),
        // Rust's shortest round-trippable `f64` Display, not a fixed decimal count --
        // this feeds back into the form's `LineEdit`, so it must read back exactly
        // what `solve` (or the user) produced.
        // (noise below 1e-8 is dropped: `0.6525000000000001` reads `0.6525`)
        MeetConstraint::ScaleReference(value) => (2, tidy_text(*value)),
    }
}

/// The Tier form's fields for one flat tier, as the inspector shows them (`tier_form_fields`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TierForm {
    /// The row this form shows, as the Save action receives it.
    pub index: i32,
    /// The Angle field: the relation text with `=` first for a driven tier, as the Angle field
    /// shows it, else the plain positive angle at full precision.
    pub angle: String,
    /// The Meets segment bar: 0 Unspecified Vertex, 1 Named Facet(s), 2 Exact Scale Value,
    /// 3 Cut to Depth (mm), 4 Girdle Thickness, 5 Table Width, 6 Center Point.
    pub constraint_kind: i32,
    /// The Meets text; empty for kinds 0 and 6.
    pub constraint_text: String,
    /// The Name field: the table's Name column text, the tier's code for an unnamed or
    /// old-style-labelled tier.
    pub name: String,
    /// The Indices field.
    pub indices: String,
}

/// The Tier form's fields for the tier at `index`, exactly as the inspector shows them.
///
/// One source for the tier table's rows, the Next button's tier recipes and the test sims:
/// `angle` is the relation text with `=` first for a driven tier (as the Angle field shows
/// it) and else the plain positive angle at full precision; `constraint_kind` and
/// `constraint_text` are [`constraint_kind_and_text`]'s, with names as the table shows them;
/// `name` is the Name column's text; `indices` is the Indices field's text. `None` when the
/// design has no flat tier at `index`.
#[must_use]
pub fn tier_form_fields(design: &Design, index: usize) -> Option<TierForm> {
    let tier = design.tiers.get(index)?;
    let labels = crate::tier_label::flat_labels(&design.tiers);
    let shown_name = crate::tier_label::shown_name_in(design, &labels, index);
    let shown_meets = crate::tier_save::meets_as_shown_with(design, &labels, &tier.constraint);
    let indices = tier
        .indices
        .iter()
        .copied()
        .map(full_precision)
        .collect::<Vec<_>>()
        .join(", ");
    Some(tier_form_fields_with(
        design,
        index,
        tier,
        Some(&shown_name),
        shown_meets.as_ref(),
        indices,
    ))
}

/// [`tier_form_fields`] from the shown name, the shown Meets and the Indices field text a row
/// list has already computed, so the tier table builds its rows from the same source without
/// computing the label list once per row.
pub(super) fn tier_form_fields_with(
    design: &Design,
    index: usize,
    tier: &ConstraintTier,
    shown_name: Option<&str>,
    shown_meets: Option<&MeetConstraint>,
    indices: String,
) -> TierForm {
    let (constraint_kind, constraint_text) = constraint_kind_and_text(
        shown_meets.unwrap_or(&tier.constraint),
        design.tier_target(index),
    );
    let angle = design.relation_text(index).map_or_else(
        || full_angle_text(tier.angle_deg),
        |text| format!("={text}"),
    );
    TierForm {
        index: i32::try_from(index).unwrap_or(i32::MAX),
        angle,
        constraint_kind,
        constraint_text,
        name: shown_name.map_or_else(|| crate::tier_label::position_label(index), str::to_owned),
        indices,
    }
}

/// The unrounded angle as the edit fields show it, a magnitude.
///
/// It is the number a field starts with when saving it untouched must change nothing.
#[must_use]
pub fn full_angle_text(angle_deg: f64) -> String {
    full_precision(angle_deg.abs())
}

/// The tier table's ANGLE cell text, always two decimals.
///
/// A nudge leaves `f64` noise (e.g. `-40.300000000000004`) that would read as a broken number.
/// Only the display is rounded, never the stored value. The inline editor re-seeds from
/// [`TierRow::angle_full`] and the tier-edit form from [`TierRow::angle_seed`] instead, so a
/// re-save cannot round a value the design holds exactly and a driven tier keeps its relation.
#[must_use]
pub fn format_angle_cell(angle_deg: f64) -> String {
    format!("{angle_deg:.2}")
}

/// One index-wheel position's display text: an integer when the position is within 1e-9 of a
/// whole tooth (on either side), else two decimals.
///
/// A genuinely fractional index (see `ManufacturabilityWarning::FractionalIndex`) keeps its
/// fraction, and `-0.0` prints as `0`.
#[must_use]
pub fn format_index_value(value: f64) -> String {
    let tooth = value.round();
    if (value - tooth).abs() < 1e-9 {
        if tooth == 0.0 {
            "0".to_owned()
        } else {
            format!("{tooth:.0}")
        }
    } else {
        let text = format!("{value:.2}");
        let unsigned_zero = text
            .strip_prefix('-')
            .is_some_and(|digits| digits.chars().all(|c| c == '0' || c == '.'));
        if unsigned_zero {
            text[1..].to_owned()
        } else {
            text
        }
    }
}

/// Builds one [`IndexChip`] per entry in `indices`, flagging the occurrences also present in
/// `detached`.
///
/// The chip row is kept apart from [`TierRow`], which the desktop builds on a worker thread;
/// the Slint chip model is `Rc`-backed and cannot cross threads.
///
/// A plain epsilon comparison is enough: `detached` holds values copied verbatim from `indices`,
/// never wrapped, so no gear-wraparound normalization is needed.
#[must_use]
pub fn index_chip_items(indices: &[f64], detached: &[f64]) -> Vec<IndexChip> {
    indices
        .iter()
        .map(|&position| IndexChip {
            position: pleochroma::cast::f64_to_f32(position),
            label: format_index_value(position),
            detached: detached.iter().any(|&d| (d - position).abs() < 1e-9),
        })
        .collect()
}

/// Display text for a tier's `imported_meet`: what the source `.asc` file's `G` field claimed.
/// `""` when there is nothing to adopt, which also decides whether the Adopt button shows.
pub(super) fn imported_meet_text(imported_meet: Option<&MeetConstraint>) -> String {
    match imported_meet {
        Some(MeetConstraint::MeetExisting) => "meets an unspecified vertex".to_string(),
        Some(MeetConstraint::MeetNamed(names)) => format!("meets {}", names.join(", ")),
        // `Design::from_asc_schedule` never actually stores this variant here, but a
        // future non-exhaustive addition should degrade to "nothing to show," not panic.
        None | Some(MeetConstraint::ScaleReference(_)) => String::new(),
    }
}

/// A short label for `units` (`orbit::orbit_units`'s decomposition of one tier's
/// `indices`) plus whether it should be flagged amber. Empty/`false` for a tier with
/// nothing to link (0 or 1 occurrence).
pub(super) fn orbit_status_text(units: &[OrbitUnit]) -> (String, bool) {
    if units.iter().all(|u| u.members.len() <= 1) {
        return (String::new(), false);
    }
    match units {
        [one] => {
            if one.is_complete() {
                (format!("orbit x{}", one.members.len()), false)
            } else {
                (
                    format!("{}/{} orbit", one.members.len(), one.expected_len),
                    true,
                )
            }
        }
        // Every unit incomplete is a `mixed_fold` (not symmetric); a partly complete set is
        // a common, benign partial orbit, so it keeps its count.
        many => {
            let incomplete = many.iter().filter(|u| !u.is_complete()).count();
            if incomplete == 0 {
                (format!("{} orbits", many.len()), false)
            } else if incomplete == many.len() {
                ("not symmetric".to_string(), true)
            } else {
                (
                    format!("{} orbits ({incomplete} incomplete)", many.len()),
                    true,
                )
            }
        }
    }
}

/// Counts the tiers that would have incomplete orbits under a proposed symmetry order and mirror.
///
/// Works on a copy of `design.meta` with only the two symmetry fields replaced, so `design` is
/// not touched. Each tier is counted by the same rule as its orbit badge ([`orbit_status_text`]),
/// so the count agrees with the rows once the change is applied.
#[must_use]
pub fn tiers_incomplete_under_proposed_symmetry(
    design: &Design,
    symmetry_order: u32,
    mirror: bool,
) -> usize {
    let mut proposed_meta = design.meta.clone();
    proposed_meta.symmetry_order = symmetry_order;
    proposed_meta.mirror = mirror;
    design
        .tiers
        .iter()
        .filter(|tier| {
            let units = pleochroma_cut_core::orbit_units(&tier.indices, &proposed_meta);
            orbit_status_text(&units).1
        })
        .count()
}

/// One tier's display label for a validation-banner mention: `tier 5 (shown name)`.
///
/// The shown name is the Name column's: the tier's own name, or its code when the name is
/// blank or an old-style label. A position the design does not have reads `tier 5`. 1-based
/// to match the tier table's own `#` column, which is what a cutter actually reads off screen.
#[must_use]
pub fn tier_label(design: &Design, tier_index: usize) -> String {
    crate::tier_label::numbered_tier_label(design, tier_index)
}

/// Sets [`TierRow::multi_selected`] on every row from `multi_selected`.
///
/// The row builders always clear the flag, so a caller that rebuilds the whole tier list applies
/// this afterwards. Toggling a selection changes nothing in `Design`, so the rows already shown
/// are patched rather than rebuilt.
pub fn apply_multi_selection(
    rows: &mut [TierRow],
    multi_selected: &std::collections::BTreeSet<usize>,
) {
    for row in rows {
        row.multi_selected =
            usize::try_from(row.index).is_ok_and(|index| multi_selected.contains(&index));
    }
}

/// The first name in `names` (a `MeetConstraint::MeetNamed` constraint's typed list) that
/// does not resolve against `design`'s current tiers.
///
/// Uses the same [`MeetNameResolver`] as the solver, so a name the solver would silently drop
/// is caught when the tier is saved. A name that is the code the tier table shows a tier by
/// (`crate::tier_save::tier_shown_as`) is no unknown name either: the save reads it as that
/// tier (`crate::tier_save::meets_as_stored`).
///
/// `None` when every name resolves to a tier or is a meet-point word or connective
/// (`TokenResolution::Ignorable`).
#[must_use]
pub fn first_unresolved_meet_name(design: &Design, names: &[String]) -> Option<String> {
    let inputs = design.meet_tier_inputs();
    let resolver = MeetNameResolver::new(&inputs);
    names
        .iter()
        .find(|name| {
            crate::tier_save::tier_shown_as(design, name).is_none()
                && matches!(resolver.resolve_token(name), TokenResolution::Unresolved)
        })
        .cloned()
}

/// The design's own representative crown/pavilion facet angles, in degrees (magnitudes).
///
/// For the crown-window margin ([`tier_margin_and_risk`]) and the proportion verdict's angle
/// metrics: the tier whose name contains "main" (case-insensitive) on each side, or else the
/// tier with the largest magnitude on that side. `None` on a side with no tier.
///
/// The standard templates name their main facets "Crown Main" and "Pavilion Main", so they
/// resolve to the main facet; a hand-authored design falls back to the largest.
///
/// Sides come from [`classify_blocks`], not the sign of `angle_deg`: a girdle tier's angle is
/// about 90 degrees, so a sign test would read it as a crown or pavilion facet.
#[must_use]
pub fn representative_crown_and_pavilion_angles_deg(design: &Design) -> (Option<f64>, Option<f64>) {
    let blocks = classify_blocks(&design.meet_tier_inputs());
    representative_crown_and_pavilion_angles_with(design, &blocks)
}

/// [`representative_crown_and_pavilion_angles_deg`] for a caller that already classified the
/// design's tiers with [`classify_blocks`], so the meet inputs are not read a second time.
pub(super) fn representative_crown_and_pavilion_angles_with(
    design: &Design,
    blocks: &[Block],
) -> (Option<f64>, Option<f64>) {
    let mut crown_main: Option<f64> = None;
    let mut crown_largest: Option<f64> = None;
    for (tier, block) in design.tiers.iter().zip(blocks) {
        if *block != Block::Crown {
            continue;
        }
        let angle = tier.angle_deg;
        crown_largest = Some(crown_largest.map_or(angle, |m| angle.max(m)));
        if tier.name.to_lowercase().contains("main") {
            crown_main = Some(crown_main.map_or(angle, |m| angle.max(m)));
        }
    }
    (
        crown_main.or(crown_largest),
        representative_pavilion_angle_of(design, blocks, &[]),
    )
}

/// The design's representative pavilion facet angle (magnitude, degrees).
///
/// For a caller that already classified the design's tiers with [`classify_blocks`]: the
/// pavilion tier whose name contains "main" (case-insensitive), or else the pavilion tier with
/// the largest magnitude; `None` when the design has no pavilion tier.
///
/// `overrides` holds `(tier_index, angle)` pairs read in place of those tiers' own angles, so a
/// candidate with new angles is read without copying the design; a later entry for the same
/// tier wins.
#[must_use]
pub fn representative_pavilion_angle_of(
    design: &Design,
    blocks: &[Block],
    overrides: &[(usize, f64)],
) -> Option<f64> {
    let mut pavilion_main: Option<f64> = None;
    let mut pavilion_largest: Option<f64> = None;
    for (index, (tier, block)) in design.tiers.iter().zip(blocks).enumerate() {
        if *block != Block::Pavilion {
            continue;
        }
        let angle = overrides
            .iter()
            .rev()
            .find(|&&(at, _)| at == index)
            .map_or(tier.angle_deg, |&(_, angle)| angle);
        let magnitude = angle.abs();
        pavilion_largest = Some(pavilion_largest.map_or(magnitude, |m| magnitude.max(m)));
        if tier.name.to_lowercase().contains("main") {
            pavilion_main = Some(pavilion_main.map_or(magnitude, |m| magnitude.max(m)));
        }
    }
    pavilion_main.or(pavilion_largest)
}

/// One tier's MARGIN cell before it is formatted: the margin in degrees, its risk level
/// and whether it is a crown-window estimate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TierMargin {
    /// The signed margin in degrees; positive means past the critical angle.
    pub margin_deg: f64,
    /// `0` safe, `1` marginal, `2` windows.
    pub level: i32,
    /// A crown margin is an estimate against the design's representative pavilion angle.
    pub is_estimate: bool,
}

/// One tier's margin and risk level, by `block`.
///
/// Pavilion tiers read the table-only critical-angle margin. Crown tiers read the crown-window
/// estimate against `pavilion_partner_deg`. A girdle tier, a flat table or culet (a horizontal
/// angle, [`is_horizontal_angle`], where light leaves straight by design), or a crown tier with
/// no pavilion angle gives `None`: nothing to show. `n_d` is the design's effective
/// refractive index (`Design::effective_refractive_index_with`).
///
/// `block` is the caller's [`classify_blocks`] result, not inferred from the angle: a girdle
/// tier's angle is about 90 degrees, so its size does not say which side it is on.
pub(super) fn tier_margin(
    tier_angle_deg: f64,
    block: Block,
    n_d: f64,
    pavilion_partner_deg: Option<f64>,
) -> Option<TierMargin> {
    let risk_level_of = |risk: pleochroma_cut_core::Risk| match risk {
        pleochroma_cut_core::Risk::Safe => 0,
        pleochroma_cut_core::Risk::Marginal => 1,
        pleochroma_cut_core::Risk::Windows => 2,
    };
    if is_horizontal_angle(tier_angle_deg) {
        return None;
    }
    match block {
        Block::Pavilion => Some(TierMargin {
            margin_deg: pleochroma_cut_core::tier_margin_deg(tier_angle_deg, n_d),
            level: risk_level_of(pleochroma_cut_core::windowing_risk(tier_angle_deg, n_d)),
            is_estimate: false,
        }),
        Block::Crown => {
            let pavilion_deg = pavilion_partner_deg?;
            Some(TierMargin {
                margin_deg: pleochroma_cut_core::crown_window_margin_deg(
                    pavilion_deg,
                    tier_angle_deg,
                    n_d,
                ),
                level: risk_level_of(pleochroma_cut_core::crown_windowing_risk(
                    pavilion_deg,
                    tier_angle_deg,
                    n_d,
                )),
                is_estimate: true,
            })
        }
        Block::Girdle => None,
    }
}

/// The margin text and risk level for one tier, by `block`.
///
/// [`tier_margin`]'s margin formatted as `"+3.2°"`, suffixed `" (est.)"` for a crown estimate
/// so it is not taken for the table-only certainty of a pavilion margin; `("", -1)` when
/// there is nothing to show. `n_d` is the design's effective index, as in [`tier_margin`].
pub(super) fn tier_margin_and_risk(
    tier_angle_deg: f64,
    block: Block,
    n_d: f64,
    pavilion_partner_deg: Option<f64>,
) -> (String, i32) {
    let Some(margin) = tier_margin(tier_angle_deg, block, n_d, pavilion_partner_deg) else {
        return (String::new(), -1);
    };
    let suffix = if margin.is_estimate { " (est.)" } else { "" };
    (
        format!("{:+.1}\u{b0}{suffix}", margin.margin_deg),
        margin.level,
    )
}
