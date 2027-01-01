use super::failure::{Failure, RefusedAction};
use super::{
    OpticsProposal, PATH_RANGE_MM, PhysicsState, STRENGTH_RANGE, SolveJob, SolveKind, host_prefill,
    impossible_reason, offered_elements, pos_to_amount, prefill::recipe_proposal, refresh,
    share_unit_size, share_units, shared_out, typical_amount, valid_treatments,
};
use pleochroma::optics::chromophore::{ChromophoreCatalogue, ColorRecipe, fermi};
use pleochroma_cut_core::material::{ActiveColor, ColorMode};
use std::collections::BTreeSet;

/// How a change enters the undo stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UndoStep {
    /// One step.
    Whole,
    /// Part of a drag that `release` commits.
    Drag,
}

impl PhysicsState {
    // ---- mode ----

    /// Switches mode. Physics: keeps an existing recipe or returns the solver job that fits
    /// the *current fantasy color* into the host. Fantasy: keeps the
    /// recipe, seeds a default fantasy color from the physics color. Any in-flight solve is
    /// cancelled. `fantasy_rgb_from_dialog` is the dialog's selected preset color (`None` for
    /// "Custom (keep)", which keeps the stored payload).
    pub fn set_mode(
        &mut self,
        physics: bool,
        fantasy_rgb_from_dialog: Option<[f32; 3]>,
        catalogue: &ChromophoreCatalogue,
    ) -> Option<SolveJob> {
        self.cancel_solves();
        if let Some(rgb) = fantasy_rgb_from_dialog {
            self.mode.set_fantasy_rgb(rgb);
        }
        if !physics {
            self.mode.switch_to_fantasy();
            return None;
        }
        let needs_solve = self.mode.last_recipe.is_none();
        self.mode.active = ActiveColor::Physics;
        if needs_solve {
            let lab = self.mode.fantasy_target_lab();
            return Some(self.begin_solve(SolveKind::InitialFromFantasy, lab, None, catalogue));
        }
        None
    }

    /// Applies a free fantasy color pick: Fantasy becomes the active mode.
    ///
    /// The recipe stays parked in the payload. With the physics editor visible the picker only
    /// exists in Fantasy mode, so this changes nothing there; with it hidden the picker is also
    /// offered over a stored physics recipe.
    pub fn set_fantasy_pick(&mut self, rgb: [f32; 3]) {
        self.cancel_solves();
        self.mode.set_fantasy_rgb(rgb);
        self.mode.active = ActiveColor::Fantasy;
        self.asks.fantasy_picked = true;
    }

    /// A fixed color was chosen while the physics editor is hidden: the material goes Fantasy.
    ///
    /// The color comes from a preset swatch, a kept color or a template that carries one. The
    /// recipe stays parked in the payload, so saving keeps both.
    ///
    /// Unlike [`Self::set_mode`], an explicit color is never re-seeded from the recipe -- not
    /// even "Clear", whose all-zero triple the default-color test of
    /// `ColorMode::switch_to_fantasy` would take for "no color set yet".
    pub fn choose_fixed_color(&mut self, rgb: [f32; 3]) {
        self.cancel_solves();
        self.mode.set_fantasy_rgb(rgb);
        self.mode.active = ActiveColor::Fantasy;
    }

    /// Puts the fixed color of a kept color back; an equal one changes nothing, so an untouched
    /// material stays untouched.
    pub fn set_fixed_rgb(&mut self, rgb: [f32; 3]) {
        if self.mode.fantasy_rgb.map(f32::to_bits) != rgb.map(f32::to_bits) {
            self.mode.set_fantasy_rgb(rgb);
        }
    }

    /// The fixed color a switch to Fantasy would give the recipe in force, `None` without one.
    #[must_use]
    pub fn recipe_rgb(&self) -> Option<[f32; 3]> {
        if !self.is_physics() || self.recipe().is_none() {
            return None;
        }
        let mut mode = self.mode.clone();
        mode.switch_to_fantasy();
        Some(mode.fantasy_rgb)
    }

    // ---- host ----

    /// Chooses the host `host_id`: a fresh recipe for it (the old one goes on the undo stack),
    /// and a prefill of the optics.
    pub fn select_host(&mut self, host_id: &str, catalogue: &ChromophoreCatalogue) -> bool {
        let (Some(host), Some(blank)) = (
            catalogue.host(host_id),
            self.blank_recipe(host_id, catalogue),
        ) else {
            return false;
        };
        self.cancel_solves();
        if self.host_id != host_id || self.recipe().is_none_or(|r| r.host != host_id) {
            self.push_history();
            self.locked.clear();
            self.target = None;
            self.summary = None;
            self.found.clear();
            self.host_id = host_id.to_string();
            self.propose(OpticsProposal::Host(host_prefill(host, Some(&blank))));
            self.mode.last_recipe = Some(blank);
        }
        true
    }

    /// A pattern color replaces the material's color: the state starts anew, as if the dialog had
    /// just opened over it. A running search ends; the choices that are not part of the color
    /// (the view and the two search settings) stay.
    pub(in crate::gui::optics) fn take_pattern_color(&mut self) {
        self.cancel_solves();
        let mut fresh = Self::fresh(
            ColorMode::fantasy([0.0; 3]),
            "",
            std::mem::take(&mut self.host_id),
            self.stone_width_mm,
            self.generation,
        );
        fresh.view_fractions = self.view_fractions;
        fresh.search_evals = self.search_evals;
        fresh.search_max_items = self.search_max_items;
        *self = fresh;
    }

    /// A pattern color was stored while the cutter's recipe is kept: the recipe is from now on
    /// compared with the pattern's color, so it stays unsaved.
    pub(in crate::gui::optics) fn rebase_on_pattern_color(&mut self) {
        self.baseline = ColorMode::fantasy([0.0; 3]);
        self.opened_json.clear();
    }

    /// What the latest host or mix change proposes for the optics form, once.
    pub const fn take_prefill(&mut self) -> Option<OpticsProposal> {
        self.pending_prefill.take()
    }

    /// The one way a recipe changes: the changed recipe is resolved first and taken only when
    /// that worked. `false`: nothing changed, and the note names `action`.
    pub(super) fn change_recipe(
        &mut self,
        step: UndoStep,
        action: RefusedAction,
        catalogue: &ChromophoreCatalogue,
        change: impl FnOnce(&mut ColorRecipe),
    ) -> bool {
        let next = self
            .recipe()
            .cloned()
            .or_else(|| self.blank_recipe(&self.host_id, catalogue))
            .and_then(|mut next| {
                change(&mut next);
                refresh(&mut next, catalogue).ok().map(|()| next)
            });
        let Some(next) = next else {
            self.failure = Some(Failure::Refused(action));
            return false;
        };
        if self.solving {
            self.cancel_solves();
        }
        self.failure = None;
        match step {
            UndoStep::Whole => self.push_history(),
            UndoStep::Drag => self.begin_drag(),
        }
        let proposal = catalogue
            .host(&self.host_id)
            .and_then(|host| recipe_proposal(host, self.recipe(), &next));
        self.mode.last_recipe = Some(next);
        self.drop_stray_locks();
        if let Some(proposal) = proposal {
            self.propose(proposal);
        }
        true
    }

    /// A lock belongs to an entry of the recipe: the others go.
    pub(super) fn drop_stray_locks(&mut self) {
        let Self { mode, locked, .. } = self;
        locked.retain(|id| {
            mode.last_recipe
                .iter()
                .flat_map(|r| &r.entries)
                .any(|e| &e.id == id)
        });
    }

    // ---- recipe edits ----

    /// The upper bound of `id`'s amount under the recipe's treatments: a species whose fraction
    /// is 0 in the treated split does not count (copper of a struck ruby glass is bounded by the
    /// colloid, not by the blue Cu2+ ion). Without a recipe the untreated bound.
    pub(super) fn max_for(&self, id: &str, catalogue: &ChromophoreCatalogue) -> f64 {
        let Some(host) = catalogue.host(&self.host_id) else {
            return 0.0;
        };
        self.recipe().map_or_else(
            || host.element_conc_max(id),
            |recipe| host.element_conc_max_split(id, &fermi::recipe_split(host, recipe)),
        )
    }

    /// The room the partner elements leave `id` in a range they share with it (a chromophore of
    /// several elements has one `conc_max` for their sum); `None` when `id` shares none.
    pub(super) fn partner_room(&self, id: &str, catalogue: &ChromophoreCatalogue) -> Option<f64> {
        let host = catalogue.host(&self.host_id)?;
        let recipe = self.recipe()?;
        host.summed_room(id, &|x| recipe.amount(x))
    }

    /// The largest amount an end member can take: what the others leave of 1.
    pub(super) fn end_member_room(
        &self,
        id: &str,
        catalogue: &ChromophoreCatalogue,
    ) -> Option<f64> {
        let host = catalogue.host(&self.host_id)?;
        if !host.end_members.iter().any(|m| m.id == id && !m.colorless) {
            return None;
        }
        let recipe = self.recipe()?;
        let others: f64 = host
            .end_members
            .iter()
            .filter(|m| !m.colorless && m.id != id)
            .map(|m| recipe.amount(&m.id))
            .sum();
        Some((1.0 - others).max(0.0))
    }

    /// A drag step of the log slider of `id` to position `pos` (no history entry until
    /// [`Self::release`]).
    pub fn set_amount_pos(&mut self, id: &str, pos: f64, catalogue: &ChromophoreCatalogue) {
        // The slider keeps its log scale over the element's whole range; the amount is capped by
        // what the other end members and the partner elements leave.
        let full = self.max_for(id, catalogue);
        let mut max = full;
        if let Some(room) = self.end_member_room(id, catalogue) {
            max = max.min(room);
        }
        if let Some(room) = self.partner_room(id, catalogue) {
            max = max.min(room);
        }
        let amount = pos_to_amount(pos, full).min(max);
        self.change_recipe(UndoStep::Drag, RefusedAction::Edit, catalogue, |recipe| {
            recipe.set_amount(id, amount);
        });
    }

    /// Sets the share of `id` in the fractions view: the others keep their proportions and fill
    /// the rest, so the total amount (in share units) stays put.
    ///
    /// No item passes its largest amount. One of the others that reaches it stays there and the
    /// rest of them take what is left ([`fill_rest`]). The share of `id` stops where it reaches
    /// its own largest amount, or where the others can take no more. The end members among the
    /// items share one budget: together they never hold more than the whole crystal.
    pub fn set_fraction(&mut self, id: &str, fraction: f64, catalogue: &ChromophoreCatalogue) {
        let Some(host) = catalogue.host(&self.host_id) else {
            return;
        };
        let Some(recipe) = self.recipe() else {
            return;
        };
        let growth = recipe.fermi.is_some() && host.fermi.is_some();
        let units = share_units(host, recipe);
        let total: f64 = units.iter().map(|(_, u)| u).sum();
        let Some(own) = units.iter().position(|(k, _)| k == id) else {
            return;
        };
        if total <= 0.0 || units.len() < 2 {
            return;
        }
        // One split (one neutrality solve with growth chemistry) serves every bound.
        let split = fermi::recipe_split(host, recipe);
        let sizes: Vec<f64> = units
            .iter()
            .map(|(k, _)| share_unit_size(host, k, growth))
            .collect();
        let maxima: Vec<f64> = units
            .iter()
            .map(|(k, _)| host.element_conc_max_split(k, &split))
            .collect();
        let caps: Vec<f64> = maxima
            .iter()
            .zip(&sizes)
            .map(|(max, size)| max / size)
            .collect();
        let values: Vec<f64> = units.iter().map(|(_, u)| *u).collect();
        let member: Vec<bool> = units
            .iter()
            .map(|(k, _)| host.end_members.iter().any(|m| &m.id == k))
            .collect();
        let filled = shared_out(&values, &caps, &member, own, fraction);
        let amounts: Vec<(String, f64)> = (0..units.len())
            .map(|i| (units[i].0.clone(), (filled[i] * sizes[i]).min(maxima[i])))
            .collect();
        self.change_recipe(UndoStep::Drag, RefusedAction::Edit, catalogue, |recipe| {
            for (k, amount) in amounts {
                recipe.set_amount(&k, amount);
            }
        });
    }

    pub(super) fn begin_drag(&mut self) {
        if self.drag_origin.is_none() {
            self.drag_origin = self.snapshot();
        }
    }

    /// A slider was released: commits the whole drag as one undo step.
    pub fn release(&mut self) {
        if let Some(origin) = self.drag_origin.take()
            && self.recipe().is_some_and(|r| *r != origin.recipe)
        {
            self.history.push(origin);
        }
    }

    /// Sets the strength (a drag step; see [`Self::release`]).
    pub fn set_strength(&mut self, strength: f64, catalogue: &ChromophoreCatalogue) {
        if !strength.is_finite() {
            return;
        }
        self.change_recipe(UndoStep::Drag, RefusedAction::Edit, catalogue, |recipe| {
            recipe.set_strength(strength.clamp(STRENGTH_RANGE.0, STRENGTH_RANGE.1));
        });
    }

    /// Sets the reference path (a drag step; see [`Self::release`]).
    pub fn set_path(&mut self, mm: f32, catalogue: &ChromophoreCatalogue) {
        if !mm.is_finite() {
            return;
        }
        self.change_recipe(UndoStep::Drag, RefusedAction::Edit, catalogue, |recipe| {
            recipe.reference_path_mm = mm.clamp(PATH_RANGE_MM.0, PATH_RANGE_MM.1);
        });
    }

    /// Adds `id` at its typical amount (undoable).
    pub fn add_item(&mut self, id: &str, catalogue: &ChromophoreCatalogue) -> bool {
        let Some(host) = catalogue.host(&self.host_id) else {
            return false;
        };
        if !offered_elements(catalogue, &self.host_id, self.recipe())
            .iter()
            .any(|e| e == id)
        {
            return false;
        }
        if self
            .recipe()
            .is_some_and(|r| impossible_reason(host, r, id).is_some())
        {
            return false;
        }
        let mut amount = typical_amount(host, id);
        if let Some(room) = self.end_member_room(id, catalogue) {
            amount = amount.min(room);
        }
        // Never fill more of a shared range than the partners leave, so the resolve does not
        // have to scale the partners down.
        if let Some(room) = self.partner_room(id, catalogue) {
            amount = amount.min(room);
        }
        self.change_recipe(UndoStep::Whole, RefusedAction::Edit, catalogue, |recipe| {
            recipe.set_amount(id, amount);
        })
    }

    /// Removes `id` and any treatment left without its required elements (undoable).
    pub fn remove_item(&mut self, id: &str, catalogue: &ChromophoreCatalogue) {
        if self
            .recipe()
            .is_none_or(|r| !r.entries.iter().any(|e| e.id == id))
        {
            return;
        }
        self.change_recipe(UndoStep::Whole, RefusedAction::Edit, catalogue, |recipe| {
            recipe.remove_entry(id);
            let valid: BTreeSet<&str> = valid_treatments(catalogue, recipe)
                .into_iter()
                .map(|t| t.id.as_str())
                .collect();
            recipe.treatments.retain(|t| valid.contains(t.as_str()));
        });
    }

    /// Toggles the solver lock of `id`.
    pub fn toggle_lock(&mut self, id: &str) {
        if self.solving {
            self.cancel_solves();
        }
        self.failure = None;
        if !self.locked.remove(id) {
            self.locked.insert(id.to_string());
        }
    }

    /// Switches a treatment on or off (undoable).
    pub fn toggle_treatment(&mut self, id: &str, active: bool, catalogue: &ChromophoreCatalogue) {
        if self
            .recipe()
            .is_some_and(|r| r.treatments.iter().any(|t| t == id) == active)
        {
            return;
        }
        self.change_recipe(UndoStep::Whole, RefusedAction::Edit, catalogue, |recipe| {
            if active {
                recipe.treatments.push(id.to_string());
            } else {
                recipe.treatments.retain(|t| t != id);
            }
        });
    }
}
