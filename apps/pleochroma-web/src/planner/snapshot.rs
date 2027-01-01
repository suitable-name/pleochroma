//! Two snapshots of the planner: the content a save stored, and the screen an open of a saved
//! plan was approved for.
//!
//! The results are unsaved while the Crystal Axis rules, the stone choices or the changed
//! layouts differ from what the last successful save of the whole list wrote (or what an
//! opened plan brought). A save answers later, so it carries the content it wrote, and only
//! that content counts as saved.
//!
//! An open reads the store after its replace question was answered. When the planner changed
//! in between, the answer was for another screen and the plan is not installed.

use super::{Planner, with_state};
use crate::{AppWindow, RoughPlanModel};
use pleochroma_cut_core::rough_plan::{
    RoughLayout, RoughModel, orientation::PlanSettingsOverrides,
};
use slint::ComponentHandle;
use std::collections::BTreeMap;

/// What of the shown results a save writes and the cutter can still change.
#[derive(Clone, PartialEq)]
struct SavedContent {
    /// The result list it belongs to.
    plan_epoch: u64,
    /// The rules and stone choices.
    overrides: PlanSettingsOverrides,
    /// The layouts changed by a re-fit or a hand turn.
    edits: BTreeMap<u32, RoughLayout>,
}

/// The content the shown results are saved as, and the saves asked for.
#[derive(Default)]
pub(super) struct Baseline {
    /// The stored content; `None` while the shown results were never saved.
    content: Option<SavedContent>,
    /// The number of the newest save request.
    requested: u64,
    /// The number of the newest request whose content became the baseline.
    applied: u64,
}

/// One save request: what it writes and which request it is.
pub(super) struct SaveTicket {
    /// The number of the request.
    seq: u64,
    /// The content as the request wrote it.
    content: SavedContent,
}

impl SaveTicket {
    /// The number of the request: no other request has it.
    pub(super) const fn number(&self) -> u64 {
        self.seq
    }
}

impl Planner {
    /// The content a save would write now.
    fn saved_content(&self) -> SavedContent {
        SavedContent {
            plan_epoch: self.plan_epoch,
            overrides: self.history.overrides.clone(),
            edits: self.history.edits.clone(),
        }
    }

    /// Whether results are shown that hold something no save has stored.
    pub(super) fn results_unsaved(&self) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|plan| !plan.layouts.is_empty())
            && self.saved.content.as_ref().is_none_or(|saved| {
                saved.plan_epoch != self.plan_epoch
                    || saved.overrides != self.history.overrides
                    || saved.edits != self.history.edits
            })
    }

    /// A result list was installed: a `fresh` plan is unsaved, an opened one is as stored.
    pub(super) fn mark_shown(&mut self, fresh: bool) {
        self.saved.content = (!fresh).then(|| self.saved_content());
    }

    /// Takes the ticket of a save of the content as it stands.
    pub(super) fn save_ticket(&mut self) -> SaveTicket {
        self.saved.requested = self.saved.requested.wrapping_add(1);
        SaveTicket {
            seq: self.saved.requested,
            content: self.saved_content(),
        }
    }

    /// The save of `ticket` stored every layout: its content is the saved one, unless a newer
    /// request already answered or another result list is shown.
    pub(super) fn saved_whole(&mut self, ticket: SaveTicket) {
        if ticket.content.plan_epoch == self.plan_epoch && ticket.seq > self.saved.applied {
            self.saved.applied = ticket.seq;
            self.saved.content = Some(ticket.content);
        }
    }

    /// Whether `ticket` is the newest request and its results are still shown.
    pub(super) const fn is_current_save(&self, ticket: &SaveTicket) -> bool {
        ticket.seq == self.saved.requested && ticket.content.plan_epoch == self.plan_epoch
    }
}

/// The planner as it was when the replacement of its content was approved.
#[derive(PartialEq)]
pub(super) struct Intent {
    /// The result list and the last plan run.
    runs: (u64, u64),
    /// The rough, its rules and stone choices, and the changed layouts.
    model: RoughModel,
    overrides: PlanSettingsOverrides,
    edits: BTreeMap<u32, RoughLayout>,
    /// The save ticks of the result rows.
    keep: Vec<bool>,
    /// The form's fields as typed.
    fields: Vec<String>,
}

impl Intent {
    /// The planner of `ui` as it is now.
    pub(super) fn capture(ui: &AppWindow) -> Self {
        let model = ui.global::<RoughPlanModel>();
        let weighed = model.get_weighed_ct().to_string();
        let fields = [
            model.get_rough_x().to_string(),
            model.get_rough_y().to_string(),
            model.get_rough_z().to_string(),
            model.get_kerf_mm().to_string(),
            model.get_allowance_mm().to_string(),
            model.get_skin_mm().to_string(),
            model.get_min_width_mm().to_string(),
            model.get_max_designs().to_string(),
            model.get_max_stones().to_string(),
            model.get_material_index().to_string(),
            model.get_use_filter().to_string(),
        ];
        with_state(|state| {
            let mut fields = fields.to_vec();
            // The carat the screen wrote itself is not something the cutter typed.
            if state.shown_carat.as_deref() != Some(weighed.as_str()) {
                fields.push(weighed);
            }
            Self {
                runs: (state.plan_epoch, state.epoch),
                model: state.history.model.clone(),
                overrides: state.history.overrides.clone(),
                edits: state.history.edits.clone(),
                keep: state
                    .shown
                    .as_ref()
                    .map_or_else(Vec::new, |plan| plan.keep.clone()),
                fields,
            }
        })
    }
}
