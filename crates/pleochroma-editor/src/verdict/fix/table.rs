//! The Add a Table fix: the table's width at a height, the height scan and the plan.
//!
//! Every candidate height is judged before it is offered. The tier's identity and name are
//! checked before any height is tried; a height keeps every crown facet and passes the Retarget
//! stone gate (`retarget::validity::judge_stone`), its table must sit above the girdle band on
//! the crown side, and it must not give a concave tool a new finding
//! ([`crate::verdict::fix_guard::new_tool_findings`]).
//!
//! The quick-add height is taken when its table is within [`QUICK_ADD_TABLE_TOLERANCE_PERCENT`]
//! percentage points of [`TARGET_TABLE_PERCENT`]; otherwise the quick-add height and the scanned
//! heights compete and the height whose table comes nearest the target wins.

use crate::{
    loading::naming::name_tokens,
    manipulate::dependents::check_generated_insertion,
    retarget::validity::{StoneAnalysis, Subject, analyze, judge_stone},
    session::check_tier_capacity,
    tier_save::names_for_flat_insertion,
    verdict::{FixPlan, fix_guard::new_tool_findings},
};
use pleochroma::{
    geometry::{meet_solver::MeetConstraint, stone_metrics::measure_solid},
    render_setup::anchor_width_of,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, design::hinge::FacetSide, is_horizontal_angle, mm_per_unit,
};

/// The mast the tier table's quick-add gives a table. The same value, so "Add a table" here
/// and the quick-add button agree on a design where the quick-add height works.
pub const QUICK_ADD_TABLE_MAST: f64 = 0.32;

/// The table width, as a percentage of the stone's width, the height scan aims for.
pub const TARGET_TABLE_PERCENT: f64 = 56.0;

/// The quick-add height is taken when its table is this many percentage points of the stone's
/// width from [`TARGET_TABLE_PERCENT`] at most; farther away, the scanned heights compete with
/// it.
pub const QUICK_ADD_TABLE_TOLERANCE_PERCENT: f64 = 10.0;

/// A table narrower than this (percent of the stone's width) is not offered.
const MIN_TABLE_PERCENT: f64 = 20.0;

/// A table wider than this (percent of the stone's width) is not offered.
const MAX_TABLE_PERCENT: f64 = 90.0;

/// How many heights the table scan tries between the girdle and the top of the stone.
const TABLE_SCAN_STEPS: usize = 16;

/// Whether the design has a table: a flat facet on the crown side.
pub(in crate::verdict) fn has_table(design: &Design) -> bool {
    design.tiers.iter().any(|tier| {
        is_horizontal_angle(tier.angle_deg)
            && FacetSide::of_angle_deg(tier.angle_deg) == FacetSide::Crown
    })
}

/// "Table", or "Table 2", "Table 3", ... when the name is taken.
fn unique_table_name(reserved: &[String]) -> Option<String> {
    let taken: std::collections::BTreeSet<_> = reserved
        .iter()
        .flat_map(|name| name_tokens(name))
        .map(str::to_ascii_lowercase)
        .collect();
    std::iter::once("Table".to_owned())
        // With N reserved tokens, at least one of N + 1 distinct names is free.
        .chain((2..=taken.len() + 1).map(|number| format!("Table {number}")))
        .find(|name| !taken.contains(&name.to_ascii_lowercase()))
}

/// The flat crown facet a table fix adds: angle 0, no index positions, pinned at `height`.
fn table_tier(name: &str, height: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg: 0.0,
        name: name.to_string(),
        indices: Vec::new(),
        constraint: MeetConstraint::ScaleReference(height),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// The table's width (percent of the stone's width) when a table at `height` is acceptable.
///
/// The stone stays valid by the Retarget gate, the table is live above the girdle band on the
/// crown side, its width is plausible, and the concave tools keep their findings.
pub(in crate::verdict) fn table_width_at(
    design: &Design,
    original: &StoneAnalysis,
    name: &str,
    height: f64,
) -> Option<f64> {
    let index = design.tiers.len();
    let mut candidate = design.clone();
    candidate
        .apply_edit(Edit::AddTier {
            index,
            tier: table_tier(name, height),
        })
        .ok()?;
    let analysis = analyze(&candidate, false);
    // The stone alone is judged: a table cuts the crown's apex away and adds a facet, so it can
    // never keep the original meet network, and `original` was analysed without a baseline.
    if !judge_stone(design, original, &analysis).is_empty() {
        return None;
    }
    let analysis = analysis.ok()?;
    if analysis.facets.tiers.last()?.alive == 0 {
        return None;
    }
    // The table sits on the crown side, above the girdle band.
    let flat = analysis
        .flats
        .iter()
        .find(|flat| flat.tier_index == index)?;
    let band_top = analysis.girdle_band?.1;
    if flat.side != FacetSide::Crown || flat.height <= band_top {
        return None;
    }
    if !new_tool_findings(design, &original.solved, &candidate, &analysis.solved).is_empty() {
        return None;
    }
    analysis
        .table_percent
        .filter(|percent| (MIN_TABLE_PERCENT..=MAX_TABLE_PERCENT).contains(percent))
}

/// The candidate whose table comes nearest [`TARGET_TABLE_PERCENT`] between the quick-add
/// height and the scanned heights.
fn nearest_to_target(quick: Option<(f64, f64)>, scanned: Option<(f64, f64)>) -> Option<(f64, f64)> {
    quick.into_iter().chain(scanned).min_by(|a, b| {
        (a.1 - TARGET_TABLE_PERCENT)
            .abs()
            .total_cmp(&(b.1 - TARGET_TABLE_PERCENT).abs())
    })
}

/// The sentence for the toast: the table's width as a share of the stone's width.
///
/// When the design has a girdle width, the height above the girdle is given in millimetres too.
fn table_message(design: &Design, original: &StoneAnalysis, height: f64, percent: f64) -> String {
    let width = measure_solid(&original.planes)
        .as_ref()
        .and_then(anchor_width_of);
    let scale = design
        .girdle_diameter_mm
        .zip(width)
        .and_then(|(girdle_mm, caliper)| mm_per_unit(girdle_mm, caliper));
    scale.map_or_else(
        || format!("Added a table {percent:.0} % of the stone's width."),
        |scale| {
            let band_top = original.girdle_band.map_or(0.0, |(_, high)| high);
            format!(
                "Added a table {percent:.0} % of the stone's width, {:.2} mm above the girdle.",
                (height - band_top) * scale
            )
        },
    )
}

pub(super) fn add_table(design: &Design) -> Result<FixPlan, String> {
    if has_table(design) {
        return Err("The design already has a table.".to_string());
    }
    let index = design.tiers.len();
    let mut tier = table_tier("Table", QUICK_ADD_TABLE_MAST);
    check_tier_capacity(
        design,
        &Edit::AddTier {
            index,
            tier: tier.clone(),
        },
    )
    .map_err(|error| crate::edit_error_text::edit_error_text(design, &error))?;
    let reserved = names_for_flat_insertion(design, index, std::slice::from_ref(&tier));
    tier.name = unique_table_name(&reserved)
        .ok_or_else(|| "No available name for the table.".to_string())?;
    check_generated_insertion(design, index, std::slice::from_ref(&tier))
        .map_err(|error| crate::edit_error_text::meet_plan_error_text(design, &error))?;

    let original = analyze(design, false).map_err(|reason| reason.message_for(Subject::Current))?;
    let quick = table_width_at(design, &original, &tier.name, QUICK_ADD_TABLE_MAST)
        .map(|percent| (QUICK_ADD_TABLE_MAST, percent));
    let found = match quick {
        Some(entry)
            if (entry.1 - TARGET_TABLE_PERCENT).abs() <= QUICK_ADD_TABLE_TOLERANCE_PERCENT =>
        {
            Some(entry)
        }
        quick => nearest_to_target(quick, scan_table(design, &original, &tier.name)),
    };
    let Some((height, percent)) = found else {
        return Err(
            "No table height keeps every crown facet, so no table is added automatically. Add \
             one by hand in the tier form."
                .to_string(),
        );
    };
    tier.constraint = MeetConstraint::ScaleReference(height);
    Ok(FixPlan {
        edit: Edit::AddTier { index, tier },
        message: table_message(design, &original, height, percent),
        select: Some(index),
        confirm: None,
    })
}

/// The table height above the girdle that keeps every crown facet and comes nearest a table of
/// [`TARGET_TABLE_PERCENT`], with its width. `None` when no scanned height works.
fn scan_table(design: &Design, original: &StoneAnalysis, name: &str) -> Option<(f64, f64)> {
    let top = original
        .mesh
        .positions
        .iter()
        .map(|vertex| vertex.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let girdle_top = original.girdle_band.map_or(0.0, |(_, high)| high);
    if !top.is_finite() || top <= girdle_top {
        return None;
    }
    (1..=TABLE_SCAN_STEPS)
        .filter_map(|step| {
            let fraction = step as f64 / (TABLE_SCAN_STEPS + 1) as f64;
            let height = fraction.mul_add(top - girdle_top, girdle_top);
            table_width_at(design, original, name, height).map(|percent| (height, percent))
        })
        .min_by(|a, b| {
            (a.1 - TARGET_TABLE_PERCENT)
                .abs()
                .total_cmp(&(b.1 - TARGET_TABLE_PERCENT).abs())
        })
}
