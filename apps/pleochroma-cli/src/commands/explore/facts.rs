//! What the reports say about a path in words: its badges, its parameters, the sentence that sums
//! up the result and the counts of what was tried. Text, JSON and CSV read the same facts.

use crate::format::{ANGLE_DECIMALS, count_noun, fixed};
use pleochroma_cut_core::explore::{
    BaseSummary, ExploreResult, FamilyTried, GirdleState, MoveParams, Path, TriedSummary,
};
use pleochroma_editor::{
    explore_view::observations::{base_observation_notice, has_measured_base},
    retarget::plan::tier_display_names,
};

/// The decimals of an amount or an offset a move carries.
const PARAM_DECIMALS: usize = 4;

/// The counts of a run's what-was-tried line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TriedTotals {
    /// The move types that applied and emitted at least one seed.
    pub(super) families: usize,
    /// The designs (seeds) tried.
    pub(super) designs: usize,
    /// The designs the gate refused: they could not be cut to meet points.
    pub(super) gate: usize,
    /// The designs dropped by the cutting-error test.
    pub(super) sensitive: usize,
    /// Residual designs without a path, including designs that did not have a score.
    pub(super) worse: usize,
    /// The designs the same as one tried earlier in the run (a run of several steps).
    pub(super) same: usize,
    /// The paths shown.
    pub(super) shown: usize,
}

/// The counts of `tried`, summed over every move type.
pub(super) fn tried_totals(tried: &TriedSummary) -> TriedTotals {
    TriedTotals {
        families: tried.families_tried(),
        designs: tried.designs_tried(),
        gate: tried
            .families
            .iter()
            .map(FamilyTried::gate_failure_count)
            .sum(),
        sensitive: tried
            .families
            .iter()
            .map(|family| family.too_sensitive)
            .sum(),
        worse: tried.families.iter().map(|family| family.worse).sum(),
        same: tried
            .families
            .iter()
            .map(|family| family.same_as_earlier)
            .sum(),
        shown: tried.families.iter().map(|family| family.shown).sum(),
    }
}

/// The what-was-tried line: "11 move types, 214 designs tried: 31 could not be cut to meet
/// points, 9 too sensitive to cutting error, 166 other designs without a path, 8 shown."
///
/// A run of several steps that met designs it had tried before adds "4 same as an earlier design"
/// before the worse count, as the app's line does.
pub(super) fn tried_line(totals: &TriedTotals) -> String {
    let same = if totals.same > 0 {
        format!("{} same as an earlier design, ", totals.same)
    } else {
        String::new()
    };
    format!(
        "{}, {} tried: {} could not be cut to meet points, {} too sensitive to cutting error, \
         {same}{} other designs without a path, {} shown.",
        count_noun(totals.families, "move type", "move types"),
        count_noun(totals.designs, "design", "designs"),
        totals.gate,
        totals.sensitive,
        totals.worse,
        totals.shown,
    )
}

/// "One", "Two" or the number, for the start of a sentence about paths.
fn count_word(count: usize) -> String {
    match count {
        1 => "One".to_string(),
        2 => "Two".to_string(),
        other => other.to_string(),
    }
}

/// The sentence that sums up a result: how many paths, and for a short result what became of the
/// other move types.
pub(super) fn result_sentence(result: &ExploreResult) -> String {
    if !has_measured_base(result) {
        return base_observation_notice(result.observations.base);
    }
    let found = result.paths.len();
    let tried = result.tried.families_tried();
    let shown = result
        .tried
        .families
        .iter()
        .filter(|family| family.shown > 0)
        .count();
    let other = tried.saturating_sub(shown);
    let mut sentence = match found {
        0 => "No path found.".to_string(),
        1 | 2 => format!(
            "{} {} found. The other {other} of the {tried} move types tried yielded no paths.",
            count_word(found),
            if found == 1 { "path" } else { "paths" }
        ),
        many => format!("{} found.", count_noun(many, "path", "paths")),
    };
    if result.stopped_early {
        sentence.push_str(" Stopped early: this is what had finished.");
    }
    sentence
}

/// The difference `now - before` of two counts.
pub(super) fn count_delta(now: usize, before: usize) -> i64 {
    let widen = |count: usize| i64::try_from(count).unwrap_or(i64::MAX);
    widen(now).saturating_sub(widen(before))
}

/// A count change as a badge: "+12 facets", "-5 facets", "+1 tier"; `None` for no change.
fn count_badge(change: i64, one: &str, many: &str) -> Option<String> {
    let noun = if change.abs() == 1 { one } else { many };
    (change != 0).then(|| format!("{change:+} {noun}"))
}

/// The names of the tiers of `path` that have no meet point, as the tier table names them.
pub(super) fn floating_names(path: &Path) -> Vec<String> {
    let names = tier_display_names(&path.design);
    path.gated
        .floating
        .iter()
        .map(|&tier| {
            names
                .get(tier)
                .cloned()
                .unwrap_or_else(|| format!("row {}", tier + 1))
        })
        .collect()
}

/// Whether the base was a meet-point design and `path` is not: the path then needs a depth set by
/// measurement on the sheet.
pub(super) const fn needs_measured_depth(path: &Path, base: &BaseSummary) -> bool {
    base.floating.is_empty() && !path.gated.floating.is_empty()
}

/// The cuttability badges of `path`, from what the gate found and never from what the move meant
/// to do. "Meet-point" is printed only when no tier floats.
pub(super) fn badges(path: &Path, base: &BaseSummary) -> Vec<String> {
    let mut badges = Vec::new();
    let floating = path.gated.floating.len();
    if floating == 0 {
        badges.push("Meet-point".to_string());
    } else {
        badges.push(format!(
            "{} without a meet point",
            count_noun(floating, "tier", "tiers")
        ));
    }
    if path.gated.table_set_by_size {
        badges.push("Table set by size".to_string());
    }
    match path.gated.girdle {
        GirdleState::Level => badges.push("Girdle level".to_string()),
        GirdleState::NotLevel => badges.push("Girdle not level".to_string()),
        GirdleState::None => {}
    }
    if path.gated.outline_changed {
        badges.push("Outline changed".to_string());
    }
    let shape = &path.figures.shape;
    badges.extend(count_badge(
        count_delta(shape.facet_count, base.facet_count),
        "facet",
        "facets",
    ));
    badges.extend(count_badge(
        count_delta(shape.tier_count, base.tier_count),
        "tier",
        "tiers",
    ));
    if let Some(size) = shape.smallest_facet_mm {
        badges.push(format!("Smallest facet {size:.2} mm"));
    }
    badges
}

/// What a move did, as a short list of its parameters; "none" when it carries none.
pub(super) fn params_text(params: &MoveParams) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !params.tier_codes.is_empty() {
        parts.push(format!("tiers {}", params.tier_codes.join(", ")));
    }
    if !params.index_set.is_empty() {
        parts.push(format!("index set of {}", params.index_set.len()));
    }
    if let Some(angle) = params.angle_deg {
        parts.push(format!("angle {}", fixed(angle.abs(), ANGLE_DECIMALS)));
    }
    if let Some(offset) = params.angle_offset_deg {
        let prec = PARAM_DECIMALS;
        parts.push(format!("angle offset {offset:+.prec$}"));
    }
    if let Some(amount) = params.amount {
        parts.push(format!("amount {}", fixed(amount, PARAM_DECIMALS)));
    }
    if let Some(teeth) = params.teeth {
        parts.push(format!("teeth {teeth:+}"));
    }
    if let Some(change) = params.count_change {
        parts.push(format!("count {change:+}"));
    }
    if !params.corner_tiers.is_empty() {
        let rows: Vec<String> = params
            .corner_tiers
            .iter()
            .map(|tier| (tier + 1).to_string())
            .collect();
        parts.push(format!("corner at rows {}", rows.join(", ")));
    }
    for (name, value) in &params.extra {
        parts.push(format!("{name} {}", fixed(*value, PARAM_DECIMALS)));
    }
    if parts.is_empty() {
        "none".to_string()
    } else {
        parts.join("; ")
    }
}
