//! Small facts about the stone and the typed numbers: angles, floors, labels of index sets and
//! corners.

use std::collections::BTreeMap;

use pleochroma::geometry::meet_solver::Block;
use pleochroma_cut_core::{
    design::{is_girdle_angle, is_horizontal_angle},
    explore::{
        BaseAnalysis, Seed,
        moves::{break_facets::BREAK_ANGLE_STEPS_DEG, merge::MERGE_MAX_ANGLE_GAP_DEG},
    },
    optics_hints::SAFE_MARGIN_DEG,
};
use pleochroma_editor::{loading::eval_number, slider_ranges::format_angle_text};

/// How many teeth of an index set the "Index Set" list prints before it cuts the line.
const SET_LABEL_TEETH: usize = 6;

/// A typed angle must stay below this many degrees; 90 is a girdle, not a facet.
const MAX_TYPED_ANGLE_DEG: f64 = 90.0;

/// The break angle offered first when the design has no main tier to start from, in degrees.
const FALLBACK_BREAK_ANGLE_DEG: f64 = 40.0;

/// The break angle offered first is kept below this, in degrees.
const MAX_DEFAULT_BREAK_ANGLE_DEG: f64 = 89.0;

/// Two teeth closer than this are the same tooth.
const SAME_TOOTH: f64 = 1e-6;

/// How far apart in angle two tiers may be to merge, as the texts on screen say it.
pub(super) fn merge_reach_text() -> String {
    format!("{MERGE_MAX_ANGLE_GAP_DEG}\u{b0}")
}

/// The number as a tooth position: whole numbers without decimals.
pub(super) fn tooth_text(tooth: f64) -> String {
    if (tooth - tooth.round()).abs() < SAME_TOOTH {
        format!("{tooth:.0}")
    } else {
        format!("{tooth:.2}")
    }
}

/// `value` rounded up to a tenth of a degree, so a printed minimum is always allowed.
pub(super) fn ceil_tenth(value: f64) -> f64 {
    (value * 10.0).ceil() / 10.0
}

/// The typed angle, a number or a calculation, above 0 and below 90. A relation is none.
pub(super) fn read_angle(text: &str) -> Option<f64> {
    let value = eval_number(text, None).ok()?;
    (value.is_finite() && value > 0.0 && value < MAX_TYPED_ANGLE_DEG).then_some(value)
}

/// The lowest angle a new pavilion facet may have: the critical angle and the safety margin.
pub(super) fn angle_floor(base: &BaseAnalysis) -> f64 {
    base.material.critical_angle_deg + SAFE_MARGIN_DEG
}

/// The sentence for a pavilion angle under `floor_deg`, which lies `margin_deg` above the
/// critical angle.
pub(super) fn floor_sentence(floor_deg: f64, margin_deg: f64) -> String {
    format!(
        "A pavilion facet must be at least {:.1}\u{b0}, {margin_deg}\u{b0} above the critical angle.",
        ceil_tenth(floor_deg)
    )
}

/// The sentence for a pavilion angle under the floor of `base`.
pub(super) fn floor_text(base: &BaseAnalysis) -> String {
    floor_sentence(angle_floor(base), SAFE_MARGIN_DEG)
}

/// Whether two index sets name the same teeth.
pub(super) fn same_teeth(left: &[f64], right: &[f64]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut first = left.to_vec();
    let mut second = right.to_vec();
    first.sort_by(f64::total_cmp);
    second.sort_by(f64::total_cmp);
    first
        .iter()
        .zip(&second)
        .all(|(one, other)| (one - other).abs() < SAME_TOOTH)
}

/// The "Index Set" label of `set`: its teeth, and the tier that already has them.
fn set_label(base: &BaseAnalysis, set: &[f64]) -> String {
    let shown: Vec<String> = set
        .iter()
        .take(SET_LABEL_TEETH)
        .map(|&tooth| tooth_text(tooth))
        .collect();
    let mut text = shown.join(", ");
    if set.len() > SET_LABEL_TEETH {
        text = format!("{text} \u{2026}");
    }
    let held = base
        .design
        .tiers
        .iter()
        .position(|tier| same_teeth(&tier.indices, set));
    match held.and_then(|tier| base.code_of(tier)) {
        Some(code) => format!("{text} (as {code})"),
        None => text,
    }
}

/// The labels of `sets`.
pub(super) fn set_labels(base: &BaseAnalysis, sets: &[Vec<f64>]) -> Vec<String> {
    sets.iter().map(|set| set_label(base, set)).collect()
}

/// Labels that are all different: a repeated label gets its number.
pub(super) fn make_unique(labels: Vec<String>) -> Vec<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let totals: Vec<usize> = labels
        .iter()
        .map(|label| labels.iter().filter(|other| *other == label).count())
        .collect();
    labels
        .into_iter()
        .zip(totals)
        .map(|(label, total)| {
            if total < 2 {
                return label;
            }
            let count = seen.entry(label.clone()).or_insert(0);
            *count += 1;
            format!("{label} ({count})")
        })
        .collect()
}

/// The "Meet At" label of a built seed: the tiers that form its corner.
pub(super) fn corner_label(seed: &Seed) -> String {
    let codes: Vec<&str> = seed
        .params
        .tier_codes
        .iter()
        .skip(1)
        .map(String::as_str)
        .collect();
    if codes.is_empty() {
        "Corner".to_owned()
    } else {
        format!("{} corner", codes.join(" \u{b7} "))
    }
}

/// The code of the tier a seed added.
pub(super) fn new_tier_code(seed: &Seed) -> String {
    seed.params
        .tier_codes
        .first()
        .cloned()
        .unwrap_or_else(|| "the new tier".to_owned())
}

/// The pavilion tiers with a real facet angle (no flat culet), as positions.
pub(super) fn pavilion_facets(base: &BaseAnalysis) -> Vec<usize> {
    facet_tiers(base, Block::Pavilion)
}

/// The tiers of `block` with a facet angle (neither horizontal nor girdle), as positions.
fn facet_tiers(base: &BaseAnalysis, block: Block) -> Vec<usize> {
    base.tiers_of_block(block)
        .into_iter()
        .filter(|&tier| {
            base.design.tiers.get(tier).is_some_and(|held| {
                !is_horizontal_angle(held.angle_deg) && !is_girdle_angle(held.angle_deg)
            })
        })
        .collect()
}

/// The lowest angle among the pavilion facet tiers, as a magnitude.
pub(super) fn lowest_pavilion_angle(base: &BaseAnalysis) -> Option<f64> {
    pavilion_facets(base)
        .into_iter()
        .filter_map(|tier| base.design.tiers.get(tier))
        .map(|held| held.angle_deg.abs())
        .min_by(f64::total_cmp)
}

/// The break angle offered first on `side` (0 pavilion, 1 crown): the main tier's angle, steeper by
/// the first step of the builder's grid.
pub(super) fn default_break_angle(base: &BaseAnalysis, side: usize) -> String {
    let block = if side == 0 {
        Block::Pavilion
    } else {
        Block::Crown
    };
    let main = facet_tiers(base, block)
        .into_iter()
        .filter_map(|tier| base.design.tiers.get(tier))
        .min_by_key(|held| held.indices.len())
        .map(|held| held.angle_deg.abs());
    let angle = main.map_or(FALLBACK_BREAK_ANGLE_DEG, |main| {
        (main + BREAK_ANGLE_STEPS_DEG[0]).min(MAX_DEFAULT_BREAK_ANGLE_DEG)
    });
    format_angle_text(angle, "")
}
