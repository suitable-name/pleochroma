//! The plain-block half of the pipeline: the block stages, plus the exact single-stone fits
//! merged into the final list.

use super::{
    PLAIN_TICKS_PER_CELL, PlanHint, PlanHooks, dp_passes, dp_ticks,
    fit_lanes::fit_single_stones_by_rule_lanes, note_found, rules_by_design, stages::run_orders,
};
use crate::rough_plan::{
    CandidateDesign, FINAL_LAYOUTS, FitInput, LayoutGroup, PLAIN_SINGLE_FITS, PlanInput,
    PlanProgress, PlanSettings, RoughBlock, RoughLayout, SINGLE_DESIGN_DPS, best_layout_valued,
    build_piece_table_lanes, choose_grid, finish_plan_lanes, merge_and_rank_valued, pareto_front,
    plan_alternatives_lanes, plan_design_cap, plan_design_cap_branch, plan_rough_for_order,
    plan_single_designs, single_fit_layouts, uniform_layouts_lanes,
};

/// The plain block of `input` over the sanitised catalogue `clean`: the block stages, then the
/// exact single-stone fits merged into the final list.
pub(super) fn plan_plain_block(
    input: &PlanInput<'_>,
    clean: &[CandidateDesign],
    lanes: usize,
    hooks: &dyn PlanHooks,
) -> Option<Vec<RoughLayout>> {
    let settings = input.settings;
    let inset = settings.skin_mm + settings.allowance_mm;
    let (Ok(region), Ok(coarse_region)) = (
        input.model.canonical_usable_halfspaces(inset),
        input.model.canonical_coarse_usable_halfspaces(inset),
    ) else {
        return Some(Vec::new());
    };
    if clean.is_empty() {
        return Some(Vec::new());
    }
    let extents = input.model.base.bounding_box_extents();
    let rough = RoughBlock {
        x_mm: extents[0],
        y_mm: extents[1],
        z_mm: extents[2],
    };
    if rough.validate().is_err() {
        return Some(Vec::new());
    }
    let mut layouts = plain_layouts(&rough, settings, clean, lanes, hooks)?;
    let fits = fit_single_stones_by_rule_lanes(
        &FitInput {
            region: &region,
            coarse_region: &coarse_region,
            hulls: input.hulls,
            settings,
            keep: PLAIN_SINGLE_FITS,
            // A plain block is never a mesh rough.
            mesh: None,
        },
        &rules_by_design(clean),
        lanes,
        hooks,
    )?;
    layouts.extend(single_fit_layouts(
        &fits,
        input.hulls,
        PLAIN_SINGLE_FITS,
        rough.volume_mm3(),
    ));
    Some(merge_and_rank_valued(
        layouts,
        FINAL_LAYOUTS,
        settings.caps(),
        clean,
    ))
}

/// The block stages over the sanitised catalogue `clean`: the piece tables, the six orders,
/// the design-cap chain, the alternatives, the single-design pass (a cap of one) or the chain's
/// second branch (a larger cap), the equal-cell pass and the refinement. This is
/// [`plan_rough`](crate::rough_plan::plan_rough) on `lanes` lanes.
pub(super) fn plain_layouts(
    rough: &RoughBlock,
    settings: &PlanSettings,
    clean: &[CandidateDesign],
    lanes: usize,
    hooks: &dyn PlanHooks,
) -> Option<Vec<RoughLayout>> {
    let mut on_progress = |event: PlanProgress| hooks.event(event);
    if !on_progress(PlanProgress::Pareto) {
        return None;
    }
    let front = pareto_front(clean);
    if front.is_empty() {
        return Some(Vec::new());
    }
    let grid = choose_grid(rough, settings);
    hooks.hint(PlanHint::Grid(grid.cells()[0]));
    hooks.hint(PlanHint::Dp(
        dp_ticks(grid.cells(), PLAIN_TICKS_PER_CELL) * dp_passes(settings),
    ));

    let table = build_piece_table_lanes(&grid, &front, lanes, &mut on_progress)?;
    let mixed = run_orders(lanes, hooks, |order, on| {
        plan_rough_for_order(&grid, &table, &front, order, on)
    })?;
    note_found(hooks, &mixed);
    let max_designs = settings.max_designs_usize();
    let (capped, alternatives, singles) = match best_layout_valued(&mixed, clean) {
        Some(best) => {
            let mut capped =
                plan_design_cap(&grid, clean, best, max_designs, lanes, &mut on_progress)?;
            // The FULL candidate list, not the front: a design dominated only by a removed
            // one may be needed once that one is gone.
            let alternatives =
                plan_alternatives_lanes(&grid, clean, best, lanes, &mut on_progress)?;
            // With a cap of one design the best designs are also solved alone; a larger cap
            // branches the chain on the second least contributing design.
            let singles = if max_designs == 1 {
                plan_single_designs(&grid, clean, SINGLE_DESIGN_DPS, lanes, &mut on_progress)?
            } else {
                capped.extend(plan_design_cap_branch(
                    &grid,
                    clean,
                    best,
                    max_designs,
                    lanes,
                    &mut on_progress,
                )?);
                Vec::new()
            };
            (capped, alternatives, singles)
        }
        None => (Vec::new(), Vec::new(), Vec::new()),
    };

    let mut groups = vec![LayoutGroup {
        pool: front,
        layouts: mixed,
    }];
    groups.extend(capped);
    groups.extend(alternatives);
    groups.extend(singles);
    groups.push(LayoutGroup {
        pool: Vec::new(),
        layouts: uniform_layouts_lanes(rough, settings, clean, lanes, &mut on_progress)?,
    });
    finish_plan_lanes(rough, settings, clean, &groups, lanes, &mut on_progress)
}
