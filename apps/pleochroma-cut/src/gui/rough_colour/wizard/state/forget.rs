//! What the wizard forgets when something it was made from changes.

use super::{State, StoredOffer, plan_binding_replaced};
use crate::gui::rough_colour::wizard::{context::PlannerContext, fitwork::SurfaceChoice};
use pleochroma_cut_core::rough_plan::colour_fit::zones::ZoneLocks;
use std::sync::atomic::Ordering;

impl State {
    /// What a job reads changed: a running job is retired, and asked to stop so it neither
    /// works on for nothing nor writes anything.
    pub fn retire_inputs(&mut self) {
        self.input_epoch += 1;
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// The saved plan of the window changed: what was loaded from the earlier one does not
    /// describe it.
    pub fn forget_loaded_colour(&mut self) {
        self.loaded_colour = None;
        self.colour_conflict = false;
    }

    /// "Reload Stored Color": drops the photos, zones and fit shown here so the saved plan's
    /// newer data can be restored into the window.
    pub fn forget_for_reload(&mut self) {
        self.forget_fit();
        self.forget_zones();
        self.prepared.fill(None);
        self.forget_loaded_colour();
    }

    /// Forgets everything computed from the rig, alignment or photos.
    pub fn forget_computed(&mut self) {
        self.retire_inputs();
        self.scene = None;
        self.drop_outlines();
        self.prepared.fill(None);
        self.calibration = None;
        self.forget_fit();
        // What was loaded from the plan is no longer in the window.
        if self.loaded_colour.is_some() {
            self.stored_offer = StoredOffer::OnRequest;
        }
    }

    /// Forgets the fit (an input of it changed). Returns whether there was one.
    pub fn forget_fit(&mut self) -> bool {
        let had_fit = self.fit.take().is_some();
        // Suggestions come from what the fit left unexplained: they go with it.
        self.suggestions.clear();
        self.forget_compare();
        had_fit
    }

    /// Forgets the zone geometry with its locks, selection, undo list and outlines (the zones of
    /// another rough must not stay behind when a different plan is shown).
    pub fn forget_zones(&mut self) {
        self.retire_inputs();
        self.geometry = None;
        self.locks = ZoneLocks::new();
        self.selected_zone = 0;
        self.zone_undo.clear();
        self.drag_origin = None;
        self.turning_about = None;
        self.drop_outlines();
    }

    /// Forgets what belongs to the rough itself: the painted windows, the boundary marks, its
    /// photos and the kind of its surface. The white and dark frames show the empty rig and
    /// stay.
    pub fn forget_rough(&mut self) {
        self.windows.clear();
        self.marks.clear();
        self.pending_first = None;
        self.surface = SurfaceChoice::Polished;
        for files in &mut self.files {
            files.stone = None;
            files.second = None;
        }
        self.forget_zones();
        self.forget_computed();
    }

    /// Takes the planner's context. Another rough (another mesh, none, or one where there was
    /// none) forgets what belongs to the rough; another plan for the same rough forgets the fit,
    /// the prepared views and the zones. Returns whether rough or plan were replaced; the stored
    /// color of the plan is then offered again.
    pub fn take_context(&mut self, context: Option<PlannerContext>) -> bool {
        let binding = |context: Option<&PlannerContext>| context.map(|c| (c.mesh_id, c.plan_id));
        let before = binding(self.context.as_ref());
        let after = binding(context.as_ref());
        self.context = context;
        if before.map(|(mesh, _)| mesh) != after.map(|(mesh, _)| mesh) {
            self.forget_rough();
        } else if plan_binding_replaced(before, after) {
            self.forget_computed();
            self.forget_zones();
        } else {
            return false;
        }
        // Last: forgetting the computed state sets another value.
        self.forget_loaded_colour();
        self.stored_offer = StoredOffer::Due;
        true
    }
}
