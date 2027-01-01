//! The Crystal Axis in the Rough Planner: the axis of the rough, the rule stones are oriented by,
//! what the results say about each stone, and what the cutter can do with one stone.
//!
//! The logic of the orientation (the rules, the fits, the lock, the alternatives) is in
//! `pleochroma_cut_core::rough_plan::orientation`; this module is its window:
//!
//! - [`panel`]: the axis of the rough (Unknown or Set, the angles, Align to Face, Align to Edge,
//!   Fit to Crystal Length, From Color Zones). The axis is part of the rough model, so every
//!   change is one step of the shape undo stack.
//! - [`rules`]: the plan's rule and the rule of one design (Material Default, Ignore the Axis, or
//!   a rule of your own with a tolerance and Preferred or Required), each edit with its Reason
//!   one undo step.
//! - [`rows`]: the stones of the selected result with the angle of their crystal axis to the table
//!   and whether they follow the rule, and the same lines in the cut plan text.
//! - [`stone`]: the stone menu (box poses, Re-Fit This Piece, Free Orientation, Lock, Reason).
//! - [`layouts`]: the plain-data side of changed layouts and locked stones.
//! - [`material`]: the plan's material, built in or from the library.
//!
//! The window-free axis state lives in `pleochroma_editor::rough_planner::axis::state`.
//!
//! The 3D view's part (the axis drawn on the rough, picking a face or an edge, turning a stone by
//! hand) is `view::axis_gizmo`; the run's part (the rule each design is cut under, the locked
//! stones, the alternatives, the re-fit and the free kit) is
//! `pleochroma_cut_core::rough_plan::job::axis`, and `run::axis_plan` is the library store it
//! reads from.
//!
//! A plan that never sets the axis goes through none of it: nothing is drawn, no rule applies and
//! its layouts and saved plans are unchanged.

pub(super) mod layouts;
pub(super) mod material;
mod panel;
mod rows;
mod rules;
mod stone;

#[cfg(test)]
pub(in crate::gui::rough_plan) use self::stone::rows_need_refresh;
#[cfg(test)]
pub(in crate::gui::rough_plan) use self::stone::tests::start_turn;
pub(in crate::gui::rough_plan) use self::{
    panel::{apply_orientation, finish_live, set_live},
    stone::{
        finish_turn, is_turning, keeps_stones, locked_for_plan, locked_reasons_for_plan, turn,
    },
};
use super::{editing, host::Host, view};
use crate::{RoughPlanModel, gui::tutorial_events::raise_weak};
pub(super) use pleochroma_editor::rough_planner::axis::state::{
    AxisState, PickMode, PoseSignature,
};
use pleochroma_editor::{
    guide::viewing_events::ROUGH_AXIS_SET,
    rough_planner::{
        problem::FieldProblem,
        typed::ShownText,
        typed_fields::{self, FieldTexts, FieldsNow, Settled},
    },
};
use slint::ComponentHandle;
use std::rc::Rc;

/// Registers the callbacks of the axis panel, the rule editor and the stone menu.
pub(super) fn setup(host: &Rc<Host>) {
    panel::setup(host);
    rules::setup(host);
    stone::setup(host);
}

/// The texts that stand in the thirteen fields now.
fn fields_now(model: &RoughPlanModel<'_>) -> FieldsNow {
    FieldsNow {
        axis: [
            model.get_axis_tilt().into(),
            model.get_axis_azimuth().into(),
            model.get_axis_second().into(),
        ],
        plan_rule: [
            model.get_plan_rule_tolerance().into(),
            model.get_plan_rule_weight().into(),
            model.get_plan_rule_tilt().into(),
            model.get_plan_rule_azimuth().into(),
            model.get_plan_rule_reason().into(),
        ],
        design_rule: [
            model.get_design_rule_tolerance().into(),
            model.get_design_rule_weight().into(),
            model.get_design_rule_tilt().into(),
            model.get_design_rule_azimuth().into(),
            model.get_design_rule_reason().into(),
        ],
    }
}

/// Whether any of `now` was typed over what the window wrote.
fn any_typed(kept: &[ShownText], now: &[String]) -> bool {
    kept.iter()
        .zip(now)
        .any(|(kept, text)| kept.typed(text).is_some())
}

/// Whether the axis or the plan's rule, and whether the design's rule, hold a typed text.
fn typed_groups(texts: &FieldTexts, now: &FieldsNow) -> (bool, bool) {
    (
        any_typed(&texts.axis, &now.axis) || any_typed(&texts.plan_rule, &now.plan_rule),
        any_typed(&texts.design_rule, &now.design_rule),
    )
}

/// Applies the typed texts of the axis, then those of the plan's rule and of the design's rule.
/// What was applied takes effect, also when a later text is refused.
///
/// # Errors
///
/// The first text that cannot be applied.
pub(in crate::gui::rough_plan) fn settle_fields(host: &Rc<Host>) -> Result<(), FieldProblem> {
    let now = fields_now(&host.window.global::<RoughPlanModel>());
    let known = material::picked_name(host).and_then(|name| material::known_material(host, &name));
    let presets = known
        .as_ref()
        .map(|material| host.color_presets.presets(material));
    let (outcome, settled, typed) = {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        let (plan_typed, design_typed) = typed_groups(&session.texts.fields, &now);
        let outcome = typed_fields::settle_fields(
            &mut session.history,
            &mut session.texts.fields,
            &now,
            known.as_ref().zip(presets.as_deref()),
        );
        let settled = outcome
            .as_ref()
            .map_or_else(|refused| refused.settled, |&settled| settled);
        if settled.axis {
            session.axis.note = None;
            session.axis.pick = PickMode::Off;
        }
        match &outcome {
            Ok(_) => {
                if plan_typed && session.axis.note.as_ref().is_some_and(|&(_, level)| level == 3) {
                    session.axis.note = None;
                }
                if design_typed {
                    session.axis.design_rule_error = None;
                }
            }
            Err(refused) if refused.problem.field.starts_with("design-") => {
                session.axis.design_rule_error = session
                    .texts
                    .fields
                    .design
                    .map(|design| (design, refused.problem.message.clone()));
            }
            Err(refused) => {
                session.axis.note = Some((refused.problem.message.clone(), 3));
            }
        }
        if settled != Settled::default() {
            session.after_history();
        }
        (outcome, settled, plan_typed || design_typed)
    };
    if settled != Settled::default() {
        editing::push_history_flags(host);
    }
    if typed {
        sync(host);
    }
    if settled.axis {
        view::redraw(host);
        // A tutorial step may wait for the rough's axis to be set.
        raise_weak(&host.main, ROUGH_AXIS_SET);
    }
    outcome.map(|_| ()).map_err(|refused| refused.problem)
}

/// Gives the stones the Reasons that are being typed.
pub(in crate::gui::rough_plan) fn settle_reasons(host: &Rc<Host>) {
    stone::settle_reasons(host);
}

/// Mirrors everything about the crystal axis into the window: the panel, the rules, the stone
/// being turned, the rows of the selected result; and shows the layouts the cutter changed when
/// they are not the ones on screen (after an edit, an undo or a redo).
pub(super) fn sync(host: &Rc<Host>) {
    panel::push(host);
    rules::push(host);
    stone::push(host);
    rows::push(host);
    stone::refresh_layouts(host);
    // The axis is part of what the Crystal Axis step sums up.
    super::steps::refresh(host);
    // A mesh or a locked stone decides whether the time limit applies.
    super::run::push_limit_field(host);
}

/// Mirrors the stone rows of the selected layout into the window again: what is known of a design
/// changed (its placement arrived with the picture, or its picture failed).
pub(in crate::gui::rough_plan) fn push_stone_rows(host: &Rc<Host>) {
    rows::push(host);
}

/// The pick a click on the 3D view makes now.
#[must_use]
pub(in crate::gui::rough_plan) fn pick_mode(host: &Host) -> PickMode {
    host.session.borrow().axis.pick
}

/// Sets the pick the next click makes (the first click of an edge turns the pick into the second).
pub(in crate::gui::rough_plan) fn set_pick(host: &Rc<Host>, pick: PickMode) {
    host.session.borrow_mut().axis.pick = pick;
    panel::push(host);
}
