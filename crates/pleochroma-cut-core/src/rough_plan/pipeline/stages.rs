//! The lane-split building blocks of the pipeline: the six cut orders and the refinement of the
//! best layouts of a shaped rough.
//!
//! Each block hands its independent jobs to the shared runner (`run_lanes_dynamic`), which takes
//! them in ascending order from a counter, forwards the lanes' events to the calling thread and
//! returns the results in job order. The result therefore depends neither on the lane count nor
//! on thread timing.

use super::{PlanHint, PlanHooks};
use crate::rough_plan::{
    CutOrder, PlanProgress, RoughLayout,
    parallel::{Report, run_lanes_dynamic},
};

/// The cut-order DPs on up to `min(6, lanes)` scoped threads. `work` runs one order and reports
/// through the callback it is given. `None` if any order was stopped; layouts are concatenated
/// in `CutOrder::ALL` order. Each finished order is announced as [`PlanHint::OrderFinished`].
pub(super) fn run_orders<W>(
    lanes: usize,
    hooks: &dyn PlanHooks,
    work: W,
) -> Option<Vec<RoughLayout>>
where
    W: Fn(CutOrder, &mut Report<'_>) -> Option<Vec<RoughLayout>> + Sync,
{
    let per_order = run_lanes_dynamic(
        CutOrder::ALL.to_vec(),
        lanes.min(CutOrder::ALL.len()),
        |order, report| {
            let result = work(order, report);
            hooks.hint(PlanHint::OrderFinished);
            result
        },
        &mut |event| hooks.event(event),
    )?;
    Some(per_order.into_iter().flatten().collect())
}

/// Runs `work(slot)` for every slot in `0..count` on up to `lanes` threads and returns the
/// results in slot order. A `Refine` event is reported before each slot starts; `None` if one
/// of them asks to stop, and no further slot is taken then.
pub(super) fn refine_lanes<W>(
    count: usize,
    lanes: usize,
    hooks: &dyn PlanHooks,
    work: W,
) -> Option<Vec<RoughLayout>>
where
    W: Fn(usize) -> RoughLayout + Sync,
{
    run_lanes_dynamic(
        (0..count).collect(),
        lanes,
        |slot, report| report(PlanProgress::Refine).then(|| work(slot)),
        &mut |event| hooks.event(event),
    )
}
