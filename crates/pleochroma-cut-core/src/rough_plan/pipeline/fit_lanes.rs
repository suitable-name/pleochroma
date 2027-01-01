//! The exact single-stone fit of the pipeline, spread over lanes.
//!
//! The designs are cut into chunks (about four per lane, so the lane that draws the cheap designs
//! takes more of them), screened per chunk, shortlisted once, searched and polished per chunk of
//! the shortlist, and merged once. With orientation rules the designs are grouped by rule and each
//! group is fitted under its rule. The chunks are merged in order, so the result equals the
//! sequential [`fit_single_stones_by_rule`](crate::rough_plan::fit_single_stones_by_rule) for
//! any lane count.

use std::collections::BTreeMap;

use super::{PlanHint, PlanHooks};
use crate::rough_plan::{
    DesignHull, FitInput, FitPass, FitStage, SingleFit,
    fit::SHORTLIST_MIN,
    fit_shortlisted_for_pass, fit_shortlisted_with, merge_fits, merge_fits_scored, merge_pass_fits,
    merge_rule_passes,
    orientation::ResolvedRule,
    parallel::{even_chunks, run_lanes_dynamic},
    rule_passes, screen_designs_for_pass, screen_designs_in_mesh, shortlist,
};
use std::ops::Range;

/// How many chunks of designs each lane gets on average. More chunks than lanes let the lane
/// that draws the cheap designs take more of them.
const CHUNKS_PER_LANE: usize = 4;

/// The chunks a stage over `len` designs is cut into for `lanes` lanes.
fn design_chunks(len: usize, lanes: usize) -> Vec<Range<usize>> {
    even_chunks(len, lanes.saturating_mul(CHUNKS_PER_LANE))
}

/// Screens every chunk of the hulls; the scores come back concatenated in hull order.
fn screen_in_chunks(
    input: &FitInput<'_>,
    lanes: usize,
    hooks: &dyn PlanHooks,
) -> Option<Vec<(i64, f64)>> {
    let parts = run_lanes_dynamic(
        design_chunks(input.hulls.len(), lanes),
        lanes,
        |chunk, report| {
            screen_designs_in_mesh(input.coarse_region, &input.hulls[chunk], input.mesh, report)
        },
        &mut |event| hooks.event(event),
    )?;
    Some(parts.into_iter().flatten().collect())
}

/// The hulls of `hulls` whose entry id is in the sorted `chosen`, in hull order.
fn chosen_hulls(hulls: &[DesignHull], mut chosen: Vec<i64>) -> Vec<DesignHull> {
    chosen.sort_unstable();
    hulls
        .iter()
        .filter(|hull| chosen.binary_search(&hull.entry_id).is_ok())
        .cloned()
        .collect()
}

/// Runs the exact search and the polish on the shortlisted designs, chunk by chunk.
fn fit_in_chunks(
    input: &FitInput<'_>,
    subset: &[DesignHull],
    lanes: usize,
    hooks: &dyn PlanHooks,
) -> Option<Vec<SingleFit>> {
    let parts = run_lanes_dynamic(
        design_chunks(subset.len(), lanes),
        lanes,
        |chunk, report| {
            fit_shortlisted_with(
                input.region,
                &subset[chunk],
                input.settings,
                input.mesh,
                report,
            )
        },
        &mut |event| hooks.event(event),
    )?;
    Some(parts.into_iter().flatten().collect())
}

/// The exact single-stone fit without rules, spread over `lanes` threads: screening per chunk of
/// the designs, one global shortlist, the exact search per chunk of the shortlisted designs, then
/// one merge. `None` when stopped.
fn fit_single_stones_lanes(
    input: &FitInput<'_>,
    lanes: usize,
    hooks: &dyn PlanHooks,
) -> Option<Vec<SingleFit>> {
    if input.hulls.is_empty() || input.keep == 0 {
        return Some(Vec::new());
    }
    hooks.hint(PlanHint::Fit(FitStage::Screen, input.hulls.len()));
    let scores = screen_in_chunks(input, lanes, hooks)?;
    let subset = chosen_hulls(input.hulls, shortlist(&scores, input.keep));
    hooks.hint(PlanHint::Fit(FitStage::Exact, subset.len()));
    hooks.hint(PlanHint::Fit(FitStage::Polish, subset.len()));
    let fits = fit_in_chunks(input, &subset, lanes, hooks)?;
    Some(merge_fits(fits, input.keep))
}

/// One pass `pass` of the fit over `hulls`: screening per
/// chunk, one shortlist, the exact search and polish per chunk, one merge. The same stages as
/// [`fit_single_stones_lanes`], over the pass's orientation tables and objective. The merge is
/// [`merge_pass_fits`] under the group's `rule`: a Preferred rule's pass stays whole, because
/// only the join of its passes can cut it by the rule's value. `None` when stopped.
fn fit_pass_lanes(
    input: &FitInput<'_>,
    hulls: &[DesignHull],
    (rule, pass): (Option<&ResolvedRule>, &FitPass),
    lanes: usize,
    hooks: &dyn PlanHooks,
) -> Option<Vec<SingleFit>> {
    if hulls.is_empty() {
        return Some(Vec::new());
    }
    let parts = run_lanes_dynamic(
        design_chunks(hulls.len(), lanes),
        lanes,
        |chunk, report| {
            screen_designs_for_pass(input.coarse_region, &hulls[chunk], input.mesh, pass, report)
        },
        &mut |event| hooks.event(event),
    )?;
    let scores: Vec<(i64, f64)> = parts.into_iter().flatten().collect();
    let subset = chosen_hulls(hulls, shortlist(&scores, input.keep));
    let parts = run_lanes_dynamic(
        design_chunks(subset.len(), lanes),
        lanes,
        |chunk, report| {
            fit_shortlisted_for_pass(
                input.region,
                &subset[chunk],
                input.settings,
                input.mesh,
                pass,
                report,
            )
        },
        &mut |event| hooks.event(event),
    )?;
    Some(merge_pass_fits(
        rule,
        parts.into_iter().flatten().collect(),
        input.keep,
    ))
}

/// The designs `hulls` fitted under the one `rule`: every pass of `rule_passes` in turn, joined
/// as the core's `fit_single_stones_ruled` joins them. `None` when stopped.
fn fit_group_lanes(
    input: &FitInput<'_>,
    hulls: &[DesignHull],
    rule: Option<&ResolvedRule>,
    lanes: usize,
    hooks: &dyn PlanHooks,
) -> Option<Vec<SingleFit>> {
    let mut passes = Vec::new();
    for pass in rule_passes(rule) {
        passes.push(fit_pass_lanes(input, hulls, (rule, &pass), lanes, hooks)?);
    }
    Some(merge_rule_passes(rule, passes, input.keep))
}

/// The designs of `hulls` grouped by their rule, in the order of their first appearance.
fn group_by_rule(
    hulls: &[DesignHull],
    rules: &BTreeMap<i64, ResolvedRule>,
) -> Vec<(Option<ResolvedRule>, Vec<DesignHull>)> {
    let mut groups: Vec<(Option<ResolvedRule>, Vec<DesignHull>)> = Vec::new();
    for hull in hulls {
        let rule = rules.get(&hull.entry_id).copied();
        match groups.iter_mut().find(|(known, _)| *known == rule) {
            Some((_, members)) => members.push(hull.clone()),
            None => groups.push((rule, vec![hull.clone()])),
        }
    }
    groups
}

/// Announces the totals the stages of a rule-aware fit report: every pass screens its group and
/// polishes a shortlist.
fn announce_rule_totals(
    groups: &[(Option<ResolvedRule>, Vec<DesignHull>)],
    keep: usize,
    hooks: &dyn PlanHooks,
) {
    let shortlist_cap = keep.saturating_mul(4).max(SHORTLIST_MIN);
    let (mut screens, mut shortlisted) = (0, 0);
    for (rule, members) in groups {
        let passes = rule_passes(rule.as_ref()).len();
        screens += passes * members.len();
        shortlisted += passes * members.len().min(shortlist_cap);
    }
    hooks.hint(PlanHint::Fit(FitStage::Screen, screens));
    hooks.hint(PlanHint::Fit(FitStage::Exact, shortlisted));
    hooks.hint(PlanHint::Fit(FitStage::Polish, shortlisted));
}

/// The exact single-stone fit for designs that carry orientation rules (`rules`, by entry id),
/// spread over `lanes` threads: the designs are grouped by rule, in the order of their first
/// appearance, and each group is fitted under its rule (a Required rule inside its cone, a
/// Preferred one by weight times its factor) on every lane. The grouping and merging match the
/// core's `fit_single_stones_by_rule`.
///
/// Without any rule this is the plain chunked fit. The result does not depend on the lane
/// count: chunks are merged in order. `None` when stopped.
pub(super) fn fit_single_stones_by_rule_lanes(
    input: &FitInput<'_>,
    rules: &BTreeMap<i64, ResolvedRule>,
    lanes: usize,
    hooks: &dyn PlanHooks,
) -> Option<Vec<SingleFit>> {
    if rules.is_empty() {
        return fit_single_stones_lanes(input, lanes, hooks);
    }
    if input.hulls.is_empty() || input.keep == 0 {
        return Some(Vec::new());
    }
    let groups = group_by_rule(input.hulls, rules);
    announce_rule_totals(&groups, input.keep, hooks);
    if let [(rule, members)] = groups.as_slice() {
        return fit_group_lanes(input, members, rule.as_ref(), lanes, hooks);
    }
    let mut all = Vec::new();
    for (rule, members) in &groups {
        all.extend(fit_group_lanes(
            input,
            members,
            rule.as_ref(),
            lanes,
            hooks,
        )?);
    }
    Some(merge_fits_scored(all, input.keep, &|entry_id| {
        rules.get(&entry_id).copied()
    }))
}
