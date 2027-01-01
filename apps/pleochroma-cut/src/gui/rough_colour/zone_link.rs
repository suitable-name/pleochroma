//! The wizard's side of what the Rough Planner's 3D view does with it: the
//! zone handles the view draws and drags, and the polished windows it paints on the mesh.
//!
//! The view (`gui::rough_plan::zoning_hooks`) lives in the planner's private module and never
//! touches the wizard's state; it calls the functions here, which read and change it through the
//! wizard's host. None of them holds a borrow of the wizard's state across a call back into the
//! planner. The pure parts (handles, the drag mapping, the brush, the undo step per drag) are in
//! [`super::handles`], [`super::mesh_paint`] and `wizard::state`, with their tests.

use slint::ComponentHandle as _;

use super::{
    handles::Handle,
    mesh_paint::{MeshRay, brush_radius_mm, triangles_under_brush},
    wizard::{
        actions::{radius_px, settle_typed},
        host::{edit_refusal, set_error, with_host},
        state::{State, zone_colour},
        view_model::{change_inputs, push_inputs, push_zones},
    },
};
use pleochroma_cut_core::rough_plan::colour_fit::zones::ZoneEdit;

/// The handles of the selected zone and the color to draw them in.
#[derive(Debug, Clone, PartialEq)]
pub struct HandleSet {
    /// The handles, in the rough frame.
    pub handles: Vec<Handle>,
    /// The zone's outline color (the one of its outlines on the photos).
    pub colour: [u8; 3],
}

/// The handles to show now: the wizard is open on the Fit step and a zone is selected.
///
/// `None` when the window is hidden, another step shows, no zone is selected, or the selected
/// zone has no handle left because every parameter is locked.
#[must_use]
pub fn current_handles() -> Option<HandleSet> {
    with_host(|host| {
        if !host.window.window().is_visible() {
            return None;
        }
        let state = host.state.borrow();
        let handles = state.zone_handles();
        (!handles.is_empty()).then(|| HandleSet {
            handles,
            colour: zone_colour(state.selected_zone),
        })
    })
    .flatten()
}

/// A handle drag starts: the typed numbers are taken, and the zones as they are then become the
/// origin of the drag's edits.
///
/// # Errors
///
/// A typed number is refused: the sentence, which the wizard shows too. No drag starts.
pub fn drag_begin() -> Result<(), String> {
    with_host(|host| {
        if let Err(sentence) = settle_typed(host) {
            set_error(host, &sentence);
            return Err(sentence);
        }
        host.state.borrow_mut().begin_zone_drag();
        Ok(())
    })
    .unwrap_or(Ok(()))
}

/// What the wizard did with a click on the rough.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshClick {
    /// The wizard is not painting: the click belongs to the view.
    NotUsed,
    /// The click was taken, whether or not it met the stone.
    Used,
    /// The click was taken and nothing was painted, for this reason (a full sentence).
    Refused(&'static str),
}

impl MeshClick {
    /// Whether the click is used up.
    #[must_use]
    pub const fn is_used(self) -> bool {
        !matches!(self, Self::NotUsed)
    }

    /// Why nothing was painted, when the click was refused.
    #[must_use]
    pub const fn refusal(self) -> Option<&'static str> {
        match self {
            Self::Refused(reason) => Some(reason),
            Self::NotUsed | Self::Used => None,
        }
    }
}

/// The pointer moved: `edit` (relative to the zones at the drag's start) is applied. Returns the
/// sentence to show when it is refused (a step running, a locked parameter, an invalid result).
///
/// # Errors
///
/// The edit is refused; the zones keep their last good value.
pub fn drag_to(edit: &ZoneEdit) -> Result<(), String> {
    let outcome = with_host(|host| {
        let result = host.state.borrow_mut().drag_zone(edit);
        match &result {
            // The first move drops the fit: everything that depends on it is shown again.
            Ok(true) => push_inputs(host),
            Ok(false) => push_zones(host),
            Err(_) => {}
        }
        result
    });
    match outcome {
        Some(Ok(_)) | None => Ok(()),
        Some(Err(error)) => Err(error.to_string()),
    }
}

/// The drag ended: the whole drag is one undo step. Returns whether the zones changed.
#[must_use]
pub fn drag_end() -> bool {
    with_host(|host| change_inputs(host, State::end_zone_drag)).unwrap_or(false)
}

/// A click in the 3D view along `ray` (rough frame, mm).
///
/// When the wizard is on the Surfaces step with Paint window or Erase on, the triangles under
/// the brush are painted or erased in the wizard's one set of polished windows. Returns what
/// became of the click: a used one (also a miss of the mesh, or a refusal while a step runs)
/// is not the view's.
#[must_use]
pub fn mesh_click(ray: &MeshRay) -> MeshClick {
    with_host(|host| {
        let paint_mode = host.window.get_paint_mode();
        let (mesh, index, extent) = {
            let mut state = host.state.borrow_mut();
            if !host.window.window().is_visible() || !state.paints_on_mesh(paint_mode) {
                return MeshClick::NotUsed;
            }
            // A running step works on a copy of the windows: the click is taken and refused.
            if let Some(reason) = edit_refusal(&state) {
                return MeshClick::Refused(reason);
            }
            let Some(mesh) = state
                .context
                .as_ref()
                .map(|c| std::sync::Arc::clone(&c.mesh))
            else {
                return MeshClick::NotUsed;
            };
            let Some(index) = state.pick_index() else {
                return MeshClick::NotUsed;
            };
            (mesh, index, state.extent_mm())
        };
        let radius = brush_radius_mm(radius_px(host), extent);
        let triangles = triangles_under_brush(&mesh, &index, ray, radius);
        if !triangles.is_empty() {
            change_inputs(host, |state| {
                state.paint_triangles(triangles, paint_mode == 1)
            });
        }
        MeshClick::Used
    })
    .unwrap_or(MeshClick::NotUsed)
}

#[cfg(test)]
mod tests;
