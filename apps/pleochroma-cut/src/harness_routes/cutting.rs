//! Cutting mode, the cut slider, Slice, the diagram, the tier list's ticks and the viewports'
//! picking and drag handles.

mod drag;
mod slice;
mod tiers;
mod view;
mod viewport;

pub use drag::{
    ANGLE, DEPTH, Gesture, INDEX, change_angle, change_depth, change_indices, drag_handle,
};
pub use slice::{cut_slice_in, draw_slice, flip_slice, keep_slice, toggle_symmetric};
pub use tiers::{delete_ticked_pair, require_ticked_pair, select_unselected_row, tick_pair};
pub use view::{cut_slider_targets, drag_cut_slider};
pub use viewport::{hover_facet, pick_a_facet, pick_crown_facet, pick_other_tier_facet};

pub(in crate::harness_routes) use viewport::is_diagram;

use super::{
    operator::Operator,
    table::{Route, Step, event, goal},
};
use pleochroma_editor::guide::viewing_events::{
    CUT_SLIDER_FINISHED, CUT_SLIDER_ROUGH, CUT_SLIDER_STEP, CUTTING_STEP_MARKED,
    DIAGRAM_PANEL_ENLARGED, FACET_PICKED, SLICE_CUTS_STONE, SLICE_DRAWN, SLICE_FLIPPED,
    SLICE_SYMMETRIC_TOGGLED, TIER_SELECTED,
};

/// Selects the tier called `name` with a click on its row in the tier table.
pub(super) fn select_tier(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    let row = tiers::row_of(&op.ui(), name)?;
    tiers::select_row(op, row)
}

/// The tier the drag handle and picking lessons start from.
const CROWN_MAIN: &str = "Crown Main";

/// The routes of this group.
pub const ROUTES: &[Route] = &[
    event(TIER_SELECTED, tier_selected),
    event(FACET_PICKED, facet_picked),
    goal("a tier is at another angle", angle),
    goal("a tier is at another depth", depth),
    goal("a tier is at other indices", indices),
    event(SLICE_DRAWN, drawn),
    event(SLICE_CUTS_STONE, cuts_stone),
    event(SLICE_FLIPPED, flipped),
    event(SLICE_SYMMETRIC_TOGGLED, symmetric),
    goal("TierCountAtLeast", kept).for_steps(&[("viewing-slice", "Keep the facet")]),
    event(DIAGRAM_PANEL_ENLARGED, enlarged),
    event(CUT_SLIDER_ROUGH, slider_rough),
    event(CUT_SLIDER_STEP, slider_step),
    event(CUT_SLIDER_FINISHED, slider_finished),
    event(CUTTING_STEP_MARKED, step_marked),
];

/// The drag handle lesson starts by clicking a facet; the picking lesson asks for a row.
fn tier_selected(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    if step.lesson == "viewing-drag-handles" {
        pick_crown_facet(op)
    } else {
        select_unselected_row(op)
    }
}

fn facet_picked(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    pick_a_facet(op)
}

fn angle(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    change_angle(op, step.lesson == "viewing-diagram")
}

fn depth(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    change_depth(op)
}

fn indices(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    change_indices(op)
}

fn drawn(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    draw_slice(op)
}

fn cuts_stone(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    cut_slice_in(op)
}

fn flipped(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    flip_slice(op)
}

fn symmetric(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    toggle_symmetric(op)
}

fn kept(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    keep_slice(op)
}

fn enlarged(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    view::enlarge_pavilion(op)
}

fn slider_rough(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    view::cut_slider(op, CUT_SLIDER_ROUGH)
}

fn slider_step(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    view::cut_slider(op, CUT_SLIDER_STEP)
}

fn slider_finished(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    view::cut_slider(op, CUT_SLIDER_FINISHED)
}

fn step_marked(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    view::mark_cutting_step(op)
}
