//! The shaped half of the pipeline: the positional DPs over the clipped table, the design-cap
//! chain, the leave-one-out alternatives, the exact single-stone fits, the shaped uniform pass,
//! the refinement of the best layouts and the final ranking.

use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    PlanHint, PlanHooks, SHAPED_TICKS_PER_CELL, dp_passes, dp_ticks,
    fit_lanes::fit_single_stones_by_rule_lanes,
    note_found, rules_by_design,
    stages::{refine_lanes, run_orders},
    stopped_layouts,
};
use crate::rough_plan::{
    CandidateDesign, FitInput, LayoutGroup, PlanInput, PlanProgress, PlanSettings, REFINE_TOP,
    RoughLayout, SHAPED_SINGLE_FITS, SHAPED_SINGLE_LAYOUTS, SINGLE_DESIGN_DPS, best_layout_valued,
    final_ranking_valued, flatten_groups, own_pool, pareto_front, partial_ranking_valued,
    rank_indices_valued,
    shaped::{
        BuildClipParams, ShapedAltParams, ShapedCtx, ShapedGrid, build_clipped_table_jobs,
        grid_poll_events, plan_shaped_alternatives, plan_shaped_design_cap,
        plan_shaped_design_cap_branch, plan_shaped_for_order, plan_shaped_single_designs,
        refine_shaped_capped_cancellable, shaped_uniform_layouts,
    },
    single_fit_layouts, uniform_pool,
};

/// The `Grid` events of a shaped rough's two piece tables: one per plane of the first axis for
/// the size table, and for the clipped table one per `GRID_POLL_PIECES` entries of each a-range,
/// rounded up (see `build_clipped_table_jobs`).
///
/// Only these two tables count. The leave-one-out rounds report their own `Grid` events, which a
/// progress bar routes to the alternatives stage once an `Alternatives` event was seen.
const fn shaped_grid_events(grid: &ShapedGrid) -> usize {
    let per_plane = grid.range_count(1) * grid.range_count(2);
    grid.cells[0] + grid.range_count(0) * grid_poll_events(per_plane)
}

/// A shaped rough over the sanitised catalogue `clean`.
pub(super) fn plan_shaped(
    input: &PlanInput<'_>,
    clean: &[CandidateDesign],
    lanes: usize,
    hooks: &dyn PlanHooks,
    #[cfg(test)] piece_cap: Option<usize>,
) -> Option<Vec<RoughLayout>> {
    let mut on_progress = |event: PlanProgress| hooks.event(event);
    if !on_progress(PlanProgress::Pareto) {
        return None;
    }
    let front = pareto_front(clean);
    if front.is_empty() {
        return Some(Vec::new());
    }
    let settings = input.settings;
    let caps = settings.caps();
    let partial = |groups: &[LayoutGroup], extra: Vec<RoughLayout>| {
        partial_ranking_valued(groups, extra, caps, clean)
    };
    let inset = settings.skin_mm + settings.allowance_mm;
    let (Ok(ctx), Ok(coarse_region)) = (
        ShapedCtx::new(input.model, settings),
        input.model.canonical_coarse_usable_halfspaces(inset),
    ) else {
        return Some(Vec::new());
    };
    #[cfg(test)]
    let ctx = ShapedCtx { piece_cap, ..ctx };

    // The time limit belongs to roughs with a mesh (a scan, a rough with inclusions, or a rough
    // its locked stones were left out of; `job::obeys_time_limit` is this rule for the forms): a
    // plain convex or hull rough is never armed, so none of the early exits below can happen for
    // it.
    if ctx.fit_mesh().is_some() {
        hooks.arm_deadline();
    }

    let mut groups = match dp_groups(clean, &ctx, &front, (settings, lanes), hooks) {
        Some(groups) => groups,
        // Stopped by the limit inside the tables or the six DPs: nothing to show yet.
        None if hooks.time_stopped() => return Some(Vec::new()),
        None => return None,
    };
    if hooks.time_stopped() {
        return Some(partial(&groups, Vec::new()));
    }
    let Some(single_fits) = fit_single_stones_by_rule_lanes(
        &FitInput {
            region: &ctx.usable,
            coarse_region: &coarse_region,
            hulls: input.hulls,
            settings,
            keep: SHAPED_SINGLE_FITS,
            mesh: ctx.fit_mesh(),
        },
        &rules_by_design(clean),
        lanes,
        hooks,
    ) else {
        return stopped_layouts(hooks, || partial(&groups, Vec::new()));
    };
    let single_layouts = || {
        single_fit_layouts(
            &single_fits,
            input.hulls,
            SHAPED_SINGLE_LAYOUTS,
            ctx.model_volume,
        )
    };

    let pool = uniform_pool(&front, &single_fits, clean);
    let Some(uniforms) = shaped_uniform_layouts(&ctx, &pool, settings, lanes, &mut on_progress)
    else {
        return stopped_layouts(hooks, || partial(&groups, single_layouts()));
    };
    groups.push(LayoutGroup {
        pool: Vec::new(),
        layouts: uniforms,
    });

    let (flat, group_of) = flatten_groups(&groups);
    let ranked = rank_indices_valued(&flat, REFINE_TOP, caps, clean);
    // A refinement asks `should_stop` before every boundary, so a cancel or the time limit ends
    // it inside one layout and not only between layouts. A layout refined that way is
    // incomplete, so one stop discards the whole refinement.
    let interrupted = AtomicBool::new(false);
    let should_stop = || {
        let stop = hooks.should_stop();
        if stop {
            interrupted.store(true, Ordering::Relaxed);
        }
        stop
    };
    let refined = refine_lanes(ranked.len(), lanes, hooks, |slot| {
        let index = ranked[slot];
        let group = &groups[group_of[index]];
        // The pools of the groups are sanitised already (the front and the rounds' pools come
        // from the sanitised catalogue), so a pool is used as it is.
        let own;
        let pool: &[CandidateDesign] = if group.pool.is_empty() {
            own = own_pool(clean, flat[index]);
            &own
        } else {
            &group.pool
        };
        refine_shaped_capped_cancellable(&ctx, flat[index], pool, clean, settings, &should_stop)
    });
    let Some(mut refined) = refined.filter(|_| !interrupted.load(Ordering::Relaxed)) else {
        return stopped_layouts(hooks, || partial(&groups, single_layouts()));
    };
    refined.extend(single_layouts());
    Some(final_ranking_valued(refined, &flat, &ranked, caps, clean))
}

/// The size table, the clipped table, the six DPs, the design-cap chain and the alternatives of
/// a shaped rough, as refinement groups in the plain planner's order (mixed, design cap with its
/// second branch, alternatives, single designs).
fn dp_groups(
    clean: &[CandidateDesign],
    ctx: &ShapedCtx,
    front: &[CandidateDesign],
    (settings, lanes): (&PlanSettings, usize),
    hooks: &dyn PlanHooks,
) -> Option<Vec<LayoutGroup>> {
    let mut on_progress = |event: PlanProgress| hooks.event(event);
    let grid = ctx.choose_grid(settings);
    if grid.resolution_capped() {
        tracing::info!(
            "Rough planner: the shaped grid {:?} has fewer cells than the rough's size asks for; the DP cuts at multiples of the cell and only the refinement moves a cut off the grid",
            grid.cells
        );
        hooks.hint(PlanHint::ResolutionCapped {
            asked: grid.asked_cells,
            cells: grid.cells,
        });
    }
    hooks.hint(PlanHint::Grid(shaped_grid_events(&grid)));
    hooks.hint(PlanHint::Dp(
        dp_ticks(grid.cells, SHAPED_TICKS_PER_CELL) * dp_passes(settings),
    ));

    let size_table = grid.size_table_lanes(settings, front, lanes, &mut on_progress)?;
    let clip_params = BuildClipParams {
        grid: &grid,
        front,
        non_box_planes: &ctx.non_box,
        mesh: ctx.mesh.as_deref(),
        size_table: &size_table,
        settings,
        slice: 0..grid.cells[0],
        cached_classes: None,
    };
    let clipped = build_clipped_table_jobs(&clip_params, lanes, &mut on_progress)?;
    let mixed = run_orders(lanes, hooks, |order, on| {
        plan_shaped_for_order(&grid, &clipped, ctx, front, order, settings, on)
    })?;
    note_found(hooks, &mixed);
    let chain = if let Some(best) = best_layout_valued(&mixed, clean) {
        // The alternatives and the design cap reuse the classes of the clipped table only.
        let classes = clipped.into_classes();
        let params = ShapedAltParams {
            grid: &grid,
            classes: &classes,
            ctx,
            all_designs: clean,
            best,
            settings,
            lanes,
        };
        chain_groups(&params, hooks)?
    } else {
        Vec::new()
    };
    let mut groups = vec![LayoutGroup {
        pool: front.to_vec(),
        layouts: mixed,
    }];
    groups.extend(chain);
    Some(groups)
}

/// One stage of the chain after the six orders: its groups, or none when the time limit ended it
/// (the layouts found so far stand); `None` for a stop that is not the limit.
fn limited(stage: Option<Vec<LayoutGroup>>, hooks: &dyn PlanHooks) -> Option<Vec<LayoutGroup>> {
    match stage {
        Some(groups) => Some(groups),
        None if hooks.time_stopped() => Some(Vec::new()),
        None => None,
    }
}

/// The design-cap chain, the leave-one-out alternatives and then, with a cap of one design, the
/// single-design DPs or, with a larger cap, the chain's second branch, in the plain planner's
/// stage order. Each stage is skipped once the time limit has stopped the plan. The groups are
/// the chain's (with the branch), the alternatives' and the single designs'.
fn chain_groups(params: &ShapedAltParams<'_>, hooks: &dyn PlanHooks) -> Option<Vec<LayoutGroup>> {
    let mut on_progress = |event: PlanProgress| hooks.event(event);
    // The limit may stop any stage: the layouts found so far stand.
    let mut capped = limited(plan_shaped_design_cap(params, &mut on_progress), hooks)?;
    let alternatives = if hooks.time_stopped() {
        Vec::new()
    } else {
        limited(plan_shaped_alternatives(params, &mut on_progress), hooks)?
    };
    let mut singles = Vec::new();
    if !hooks.time_stopped() {
        if params.settings.max_designs_usize() == 1 {
            // With a cap of one design the best designs are also solved alone.
            singles = limited(
                plan_shaped_single_designs(params, SINGLE_DESIGN_DPS, &mut on_progress),
                hooks,
            )?;
        } else {
            // A larger cap branches the chain on the second least contributing design.
            capped.extend(limited(
                plan_shaped_design_cap_branch(params, &mut on_progress),
                hooks,
            )?);
        }
    }
    capped.extend(alternatives);
    capped.extend(singles);
    Some(capped)
}
