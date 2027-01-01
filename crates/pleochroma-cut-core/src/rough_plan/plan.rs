//! Unified entry point for rough planning across plain block and shaped rough geometries.

use glam::DVec3;

use super::{
    Axis, BarCut, CandidateDesign, CutOrder, CutPlan, DesignHull, FINAL_TOP, LayoutCaps,
    LayoutGroup, PlacedStone, PlanProgress, PlanSettings, RoughLayout, RoughModel,
    SHAPED_UNIFORM_DESIGNS, SingleFit, SlabCut,
    pipeline::{CallbackHooks, run_plan},
    rank::{flatten_groups, merge_and_rank_valued},
    shape::RoughBase,
};

/// Single-stone fits turned into layouts for the plain block's final list: as many as the
/// list holds ([`FINAL_TOP`]).
pub const PLAIN_SINGLE_FITS: usize = FINAL_TOP;
/// Single-stone fits computed for a shaped rough (they also seed the uniform pass): twice
/// the final list ([`FINAL_TOP`]), so the uniform pass has fitted designs to start from.
pub const SHAPED_SINGLE_FITS: usize = 2 * FINAL_TOP;
/// Single-stone fits turned into layouts for the shaped rough's final list: as many as the
/// list holds ([`FINAL_TOP`]).
pub const SHAPED_SINGLE_LAYOUTS: usize = FINAL_TOP;
/// Layouts in the final list of the plain block path ([`FINAL_TOP`]).
pub const FINAL_LAYOUTS: usize = FINAL_TOP;

/// All inputs required to plan rough cuts.
#[derive(Debug, Clone)]
pub struct PlanInput<'a> {
    /// The modelled rough geometry.
    pub model: &'a RoughModel,
    /// Settings controlling kerf, allowance, skin, limits, and density.
    pub settings: &'a PlanSettings,
    /// All candidate designs to choose from.
    pub designs: &'a [CandidateDesign],
    /// Cached 3D convex outline hulls for exact single-stone fitting.
    pub hulls: &'a [DesignHull],
}

/// The execution path selected for a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanPath {
    /// Plain axis-aligned block without cuts or inclusions.
    PlainBlock,
    /// Shaped rough (cut block, block with inclusions, cylinder, or pebble).
    Shaped,
}

impl PlanInput<'_> {
    /// Determines whether the input uses the plain block or shaped planning path.
    ///
    /// Only an uncut block without inclusions takes the plain path: a block with inclusions is a
    /// mesh rough and plans on the shaped path.
    #[must_use]
    pub const fn path(&self) -> PlanPath {
        match self.model.base {
            RoughBase::Block { .. }
                if self.model.cuts.is_empty() && self.model.inclusions.is_empty() =>
            {
                PlanPath::PlainBlock
            }
            _ => PlanPath::Shaped,
        }
    }
}

/// Converts a single-stone exact fit into a 1-stone [`RoughLayout`].
///
/// The stone's piece is its bounding box in the rough frame, so the layout's
/// cut plan is one slab, one bar and one piece of that box's size.
#[must_use]
pub fn layout_from_single_fit(
    fit: &SingleFit,
    hull: &DesignHull,
    model_volume: f64,
) -> RoughLayout {
    let c = DVec3::from(fit.pose.center_mm);
    let ax = DVec3::from(fit.pose.axes[0]);
    let ay = DVec3::from(fit.pose.axes[1]);
    let az = DVec3::from(fit.pose.axes[2]);
    let s = fit.pose.mm_per_unit;

    let mut min_p = c;
    let mut max_p = c;
    if let Some((&first, rest)) = hull.vertices.split_first() {
        let place = |v: [f64; 3]| c + s * (v[0] * ax + v[1] * ay + v[2] * az);
        min_p = place(first);
        max_p = min_p;
        for &v in rest {
            let p = place(v);
            min_p = min_p.min(p);
            max_p = max_p.max(p);
        }
    }

    let stone_size_mm = (max_p - min_p).max(DVec3::ZERO).to_array();

    let dot_x = ay.x.abs();
    let dot_y = ay.y.abs();
    let dot_z = ay.z.abs();
    let table_axis = if dot_x >= dot_y && dot_x >= dot_z {
        Axis::X
    } else if dot_y >= dot_x && dot_y >= dot_z {
        Axis::Y
    } else {
        Axis::Z
    };

    let stone = PlacedStone {
        entry_id: fit.entry_id,
        piece_origin_mm: min_p.to_array(),
        piece_size_mm: stone_size_mm,
        stone_size_mm,
        table_axis,
        carat: fit.carat,
        volume_mm3: fit.volume_mm3,
        pose: fit.pose,
    };

    let cut_plan = CutPlan {
        slabs: vec![SlabCut {
            thickness_mm: stone_size_mm[0],
            bars: vec![BarCut {
                width_mm: stone_size_mm[1],
                pieces_mm: vec![stone_size_mm[2]],
            }],
        }],
    };

    let total_volume = fit.volume_mm3;
    let yield_fraction = if model_volume > 0.0 {
        total_volume / model_volume
    } else {
        0.0
    };

    RoughLayout {
        cut_order: CutOrder::Xyz,
        stones: vec![stone],
        cut_plan,
        total_carat: fit.carat,
        total_volume_mm3: total_volume,
        yield_fraction,
        exact_fit: true,
    }
}

/// The first `keep` fits as 1-stone layouts. A fit whose hull is missing is skipped and does
/// not use up one of the `keep` places: the following fits move up.
#[must_use]
pub fn single_fit_layouts(
    fits: &[SingleFit],
    hulls: &[DesignHull],
    keep: usize,
    model_volume: f64,
) -> Vec<RoughLayout> {
    fits.iter()
        .filter_map(|fit| {
            hulls
                .iter()
                .find(|h| h.entry_id == fit.entry_id)
                .map(|hull| layout_from_single_fit(fit, hull, model_volume))
        })
        .take(keep)
        .collect()
}

/// Executes the complete planning pipeline for the given input.
///
/// Dispatches to either the plain block or shaped planning path based on the model geometry.
/// Returns up to 10 ranked layouts ([`FINAL_TOP`]), with at most three per design set (see
/// [`plan_rough`](super::plan_rough)), each within both caps of the settings
/// ([`PlanSettings::max_designs`] and [`PlanSettings::max_stones`], which the searches themselves
/// respect: a stone cap finds the best layouts of at most that many stones and does not cut
/// larger ones down). The result is `None` only when cancelled via `on_progress`; invalid
/// settings ([`PlanSettings::validate`]), an invalid or empty model (the app validates the model
/// before calling), no valid design, or a rough too small for any stone all give
/// `Some(Vec::new())`.
///
/// This is [`plan_with`](super::plan_with) on one lane, which runs everything on the calling
/// thread and needs no threads (it also builds for `wasm32`); an application that wants more
/// lanes calls `plan_with` itself. The result does not depend on the lane count.
pub fn plan(
    input: &PlanInput<'_>,
    on_progress: &mut (dyn FnMut(PlanProgress) -> bool + Send),
) -> Option<Vec<RoughLayout>> {
    run_plan(
        input,
        1,
        &CallbackHooks::new(on_progress),
        #[cfg(test)]
        None,
    )
}

/// [`plan`] on a piece table of at most `piece_cap` entries, for tests that check properties of
/// a plan and not its resolution.
///
/// The plain block path has no piece table of this kind and ignores the cap.
#[cfg(test)]
pub(crate) fn plan_with_piece_cap(
    input: &PlanInput<'_>,
    piece_cap: usize,
    on_progress: &mut (dyn FnMut(PlanProgress) -> bool + Send),
) -> Option<Vec<RoughLayout>> {
    run_plan(input, 1, &CallbackHooks::new(on_progress), Some(piece_cap))
}

/// The designs of the shaped uniform pass: the best single-stone fits first,
/// then the Pareto front, deduplicated by `entry_id` and capped at
/// [`SHAPED_UNIFORM_DESIGNS`] (64).
#[must_use]
pub fn uniform_pool(
    front: &[CandidateDesign],
    fits: &[SingleFit],
    clean: &[CandidateDesign],
) -> Vec<CandidateDesign> {
    let mut pool: Vec<CandidateDesign> = Vec::new();
    let fitted = fits
        .iter()
        .filter_map(|fit| clean.iter().find(|d| d.entry_id == fit.entry_id));
    for design in fitted.chain(front) {
        if !pool.iter().any(|p| p.entry_id == design.entry_id) {
            pool.push(*design);
        }
    }
    pool.truncate(SHAPED_UNIFORM_DESIGNS);
    pool
}

/// [`partial_ranking_valued`] without caps and without rules.
#[cfg(test)]
#[must_use]
pub fn partial_ranking(groups: &[LayoutGroup], extra: Vec<RoughLayout>) -> Vec<RoughLayout> {
    partial_ranking_valued(groups, extra, LayoutCaps::NONE, &[])
}

/// The layouts to show when a plan was stopped before its refinement ran.
///
/// Every layout of `groups` and of `extra` (single-stone and uniform layouts), unrefined,
/// ranked and cut to [`FINAL_LAYOUTS`] by [`merge_and_rank_valued`]. Empty when none has a
/// stone.
///
/// Only the layouts `caps` admits (a design cap and a stone cap) are kept, ranked by their value
/// under the orientation rules of `designs` (see [`Valuer`](super::Valuer)), the order the final
/// ranking of the plan uses.
#[must_use]
pub fn partial_ranking_valued(
    groups: &[LayoutGroup],
    extra: Vec<RoughLayout>,
    caps: LayoutCaps,
    designs: &[CandidateDesign],
) -> Vec<RoughLayout> {
    let (flat, _) = flatten_groups(groups);
    let mut all: Vec<RoughLayout> = flat.into_iter().cloned().collect();
    all.extend(extra);
    merge_and_rank_valued(all, FINAL_LAYOUTS, caps, designs)
}
