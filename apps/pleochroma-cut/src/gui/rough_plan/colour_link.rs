//! The link between the Rough Planner and the Rough color wizard.
//!
//! The planner's host and the locate window's state are private to this module, so everything
//! the wizard needs from them is handed over as plain data and closures
//! ([`PlannerLink`](crate::gui::rough_colour::wizard::context::PlannerLink)). The wizard and its
//! tests are in `gui::rough_colour::wizard`; the only planner-side logic here is saying which
//! saved plan the shown results are ([`saved_plan`], and [`shown_plan`] for the wizard) and
//! telling an open wizard of changes to it ([`source_changed`]), to rigs and to alignments.

use super::{
    host::{Host, with_host},
    locate,
    run::ResultsSource,
    session::Session,
};
use crate::{
    RoughPlanModel, Zoning,
    gui::{
        messages::{self, MessageKind},
        rough_colour::wizard::{
            self,
            context::{AxisLine, PlannerContext, PlannerLink},
        },
        vault_desk::{self, Vault},
    },
};
use glam::DVec3;
use pleochroma_cut_core::rough_plan::{RoughBase, shape::hull};
use slint::ComponentHandle;
use std::rc::Rc;

/// Registers the planner's "Rough Color..." button.
pub(super) fn setup(host: &Rc<Host>) {
    super::zoning_hooks::setup(host);
    host.window.global::<Zoning>().on_open_rough_colour(|| {
        let running = with_host(|h| h.window.global::<RoughPlanModel>().get_running());
        if running == Some(false) {
            with_host(open);
        }
    });
}

/// Closes the wizard with the planner.
pub(super) fn close() {
    // The saved-plan pairing lives in the planner's session, which goes with the host.
    wizard::close();
}

/// The library the wizard works with, or the sentence that says why there is none.
fn library() -> Result<Vault, &'static str> {
    vault_desk::vault().ok_or("The library is not open yet.")
}

fn open(host: &Rc<Host>) {
    let vault = match library() {
        Ok(vault) => vault,
        Err(message) => {
            messages::tell_in(&host.window, message, MessageKind::Warning);
            return;
        }
    };
    let link = PlannerLink {
        main: host.main.clone(),
        vault,
        context: Rc::new(|| with_host(|h| context_of(h)).flatten()),
        alignment: Rc::new(locate::alignment_snapshot),
        open_locate: Rc::new(|| {
            with_host(locate::open_locate);
        }),
    };
    wizard::open(&link);
}

fn context_of(host: &Host) -> Option<PlannerContext> {
    let session = host.session.borrow();
    let RoughBase::Hull { id, .. } = session.history.model.base else {
        return None;
    };
    let mesh = hull::mesh(id)?;
    let (plan_id, rough_name) = shown_plan(&session).map_or_else(
        || (None, "Rough".to_owned()),
        |(plan_id, name)| (Some(plan_id), name),
    );
    let material = usize::try_from(host.window.global::<RoughPlanModel>().get_material_index())
        .ok()
        .and_then(|i| session.choices.get(i).map(|c| c.name.clone()))
        .unwrap_or_default();
    Some(PlannerContext {
        mesh_id: id,
        mesh,
        rough_name,
        plan_id,
        host_material: material,
        axis: axis_line_of(&session),
    })
}

/// The rough's Crystal Axis as a line through the rough's centre, long enough to cross it (the
/// locate window draws the same line), or `None` for a rough without an axis.
fn axis_line_of(session: &Session) -> Option<AxisLine> {
    let orientation = session.history.model.orientation?;
    let base = session.history.model.base;
    let diagonal = DVec3::from_array(base.bounding_box_extents()).length();
    Some(AxisLine {
        centre: base.bounding_box_centre(),
        direction: orientation.axis.direction(),
        half_mm: diagonal * 0.6,
    })
}

/// A rig or the alignment of the Locate window changed: an open wizard is told.
pub(super) fn locate_changed() {
    wizard::locate_changed();
}

/// Whether the results on screen were planned for the rough the editable model holds now. The
/// base is the rough's geometry (a hull is registered under its content id), so replacing the
/// scan A by B, or any other base change, ends the pairing of the results with the rough.
pub(super) fn results_fit_rough(session: &Session) -> bool {
    session
        .run
        .shown
        .plan_model
        .as_ref()
        .is_some_and(|planned| planned.base == session.history.model.base)
}

/// The saved plan the layouts on screen are, with its name: opened from the library, or planned
/// here and saved since. The rough being edited does not matter (see [`shown_plan`]).
pub(super) fn saved_plan(session: &Session) -> Option<(i64, String)> {
    match &session.run.shown.source {
        ResultsSource::Loaded { plan_id, name, .. } => Some((*plan_id, name.clone())),
        ResultsSource::Planned if !session.run.shown.layouts.is_empty() => session
            .saved
            .source_plan()
            .map(|(plan_id, name)| (plan_id, name.to_owned())),
        ResultsSource::Planned | ResultsSource::Detached => None,
    }
}

/// [`saved_plan`] for the Rough Color wizard: `None` also for results of another rough than the
/// one now edited, because a color is stored only for the rough the plan was made for.
pub(super) fn shown_plan(session: &Session) -> Option<(i64, String)> {
    saved_plan(session).filter(|_| results_fit_rough(session))
}

/// The saved plan of the shown results was saved, renamed or lost: the color options and
/// stone orientation choices that apply are read again, and an open wizard is told.
pub(super) fn source_changed(host: &Rc<Host>) {
    super::zoning_hooks::refresh(host);
    wizard::plan_saved();
}

/// What the library holds for a saved plan, as far as the Accept check needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui) enum StoredPlan {
    /// The plan is gone.
    Gone,
    /// The plan exists, but its base is not an imported mesh.
    NotMesh,
    /// The plan was made for the imported mesh with this registry id.
    Mesh(u64),
}

/// The registry id of the mesh a saved plan was made for, read from its stored model.
///
/// `payload` is the plan's text as Accept read it together with the plan's color
/// (`ColourRevision::plan`), or `None` when the plan is gone. No library is read here, and the
/// whole plan is parsed, so the caller holds no lock. The wizard checks the answer against the
/// mesh it fitted, so a color is never stored against another rough's plan.
///
/// It is [`StoredPlan::Gone`] without a text and [`StoredPlan::NotMesh`] when the plan's base is
/// not an imported mesh.
///
/// # Errors
///
/// The text does not parse as a plan.
pub(in crate::gui) fn stored_plan_mesh_id(payload: Option<&str>) -> Result<StoredPlan, String> {
    let Some(payload) = payload else {
        return Ok(StoredPlan::Gone);
    };
    let plan = super::saved::format::parse_and_validate_plan(payload)?;
    Ok(match plan.model.base {
        RoughBase::Hull { id, .. } => StoredPlan::Mesh(id),
        _ => StoredPlan::NotMesh,
    })
}

#[cfg(test)]
mod tests;
