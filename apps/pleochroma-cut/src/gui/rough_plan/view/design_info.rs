//! What the planner knows about the design of a planned stone: where it sits in the planner's
//! caliper frame and how wide it is, read from the library.
//!
//! The numbers a stone's piece of rough (`pleochroma_cut_core::rough_plan::stone_preform_planes`)
//! and its color (`rough_colour::preview::stage_adopt`) need to move into the design's own frame and to
//! be shown at the stone's real size. The design meshes are read on the scene thread, the
//! thumbnail thread and the thread of a hand-off to the editor, never by the window; an action
//! of the window takes a `DesignSource` from the registration here and hands it to its thread.

use super::mesh_library::{MeshLibrary, Solved};
use pleochroma_editor::rough_planner::view::design_info::design_info_of;
use std::sync::Arc;

pub(in crate::gui) use pleochroma_editor::rough_planner::hand_off::DesignInfo;

crate::gui::window_local::window_local! {
    /// The planner's design meshes, for the thread of a hand-off to the editor.
    static MESHES: Option<Arc<MeshLibrary>>, holds: Option::is_some;
}

/// Remembers the design meshes of the view (called when the view is set up).
pub(super) fn register_meshes(meshes: &Arc<MeshLibrary>) {
    MESHES.set(Some(Arc::clone(meshes)));
}

/// Forgets the registered design meshes. They read through the library database handle, so a
/// registration that outlived the planner window kept the library file open for the process.
pub(in crate::gui::rough_plan) fn release_meshes() {
    drop(MESHES.take());
}

/// The info of one solved slot, `None` for a design whose caliper width is not finite and
/// positive.
pub(super) fn info_of(solved: &Solved) -> Option<DesignInfo> {
    design_info_of(&solved.mesh, solved.placement)
}

/// The design meshes of the view, as a worker thread reads them.
pub(in crate::gui::rough_plan) struct DesignSource(Arc<MeshLibrary>);

impl DesignSource {
    /// The placement and width of the design's current library revision, and that revision,
    /// all from one read.
    ///
    /// Reads the library (and solves on a miss): never call it on the event loop.
    pub(in crate::gui::rough_plan) fn info(
        &self,
        entry_id: i64,
    ) -> Option<(DesignInfo, Option<i64>)> {
        self.0.drop_if_changed(entry_id);
        let solved = self.0.solved(entry_id).ok()?;
        Some((info_of(&solved)?, solved.stamp))
    }

    /// A source whose designs are solved from the planes and stamp `planes_of` names.
    #[cfg(test)]
    pub(in crate::gui::rough_plan) fn from_planes(
        db: Arc<std::sync::Mutex<pleochroma_vault::db::sqlite::Database>>,
        planes_of: impl Fn(i64) -> Result<(Vec<(glam::DVec3, f64)>, i64), ()> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(MeshLibrary::from_planes(db, planes_of)))
    }
}

/// The registered design meshes for a worker, `None` before the view is set up.
pub(in crate::gui::rough_plan) fn design_source() -> Option<DesignSource> {
    MESHES.with(Clone::clone).map(DesignSource)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_design_is_unknown_before_the_view_registers_its_meshes() {
        assert!(design_source().is_none());
    }
}

