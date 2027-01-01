use super::{
    LOG_SPAN, PhysicsState, edit::UndoStep, failure::RefusedAction, pos_to_amount, share_unit_size,
    total_max_ppma,
};
use pleochroma::optics::chromophore::{
    ChromophoreCatalogue,
    fermi::{self, Atmosphere, FermiInput, FermiMode, Growth},
};
use std::collections::BTreeSet;

impl PhysicsState {
    // ---- growth chemistry ----

    /// Switches growth chemistry on or off (undoable). On: the recipe gets the default conditions
    /// (melt, neutral atmosphere, charge states from the dopants) and keeps only the treatments
    /// that set Fermi conditions. Off: the old fixed valence split, so the elements and
    /// treatments only growth chemistry knows are dropped. Does nothing for a host without a
    /// Fermi model.
    pub fn set_growth_chemistry(&mut self, on: bool, catalogue: &ChromophoreCatalogue) {
        let Some(host) = catalogue.host(&self.host_id).filter(|h| h.fermi.is_some()) else {
            return;
        };
        if self.recipe().is_some_and(|r| r.fermi.is_some()) == on {
            return;
        }
        let fixed: BTreeSet<String> = catalogue
            .fixed_split_elements(&self.host_id)
            .into_iter()
            .collect();
        self.change_recipe(UndoStep::Whole, RefusedAction::Edit, catalogue, |recipe| {
            if on {
                recipe.fermi = Some(FermiInput::default());
                recipe.treatments.retain(|t| {
                    host.treatments
                        .iter()
                        .any(|x| &x.id == t && x.fermi.is_some())
                });
            } else {
                recipe.fermi = None;
                let dropped: Vec<String> = recipe
                    .entries
                    .iter()
                    .filter(|e| !fixed.contains(&e.id))
                    .map(|e| e.id.clone())
                    .collect();
                for id in &dropped {
                    recipe.remove_entry(id);
                }
                recipe.treatments.retain(|t| {
                    host.treatments
                        .iter()
                        .any(|x| &x.id == t && !x.effects.is_empty())
                });
            }
        });
    }

    /// Changes the growth conditions of a recipe with growth chemistry in one undo step (nothing
    /// is recorded when `edit` leaves them as they were).
    fn edit_fermi(&mut self, catalogue: &ChromophoreCatalogue, edit: impl FnOnce(&mut FermiInput)) {
        let Some(before) = self.recipe().and_then(|r| r.fermi) else {
            return;
        };
        let mut after = before;
        edit(&mut after);
        if after == before {
            return;
        }
        self.change_recipe(UndoStep::Whole, RefusedAction::Edit, catalogue, |recipe| {
            recipe.fermi = Some(after);
        });
    }

    /// Chooses how the crystal is grown.
    pub fn set_growth(&mut self, growth: Growth, catalogue: &ChromophoreCatalogue) {
        self.edit_fermi(catalogue, |f| f.growth = growth);
    }

    /// Chooses the growth atmosphere.
    pub fn set_atmosphere(&mut self, atmosphere: Atmosphere, catalogue: &ChromophoreCatalogue) {
        self.edit_fermi(catalogue, |f| f.atmosphere = atmosphere);
    }

    /// Chooses between the Fermi level of the dopants and a fixed one. Fixed starts at the level
    /// the dopants give now (to 0.01 eV), so the charge states do not jump.
    pub fn set_fermi_fixed(&mut self, fixed: bool, catalogue: &ChromophoreCatalogue) {
        let start = self
            .recipe()
            .and_then(|r| fermi::recipe_state(catalogue, r))
            .map_or(0.0, |s| (s.natural_ef_ev * 100.0).round() / 100.0);
        self.edit_fermi(catalogue, |f| {
            f.mode = match (fixed, f.mode) {
                (true, FermiMode::FromDopants) => FermiMode::Fixed { ef_ev: start },
                (true, kept @ FermiMode::Fixed { .. }) => kept,
                (false, _) => FermiMode::FromDopants,
            };
        });
    }

    /// A drag step of the fixed Fermi level slider, in eV above the valence band (see
    /// [`Self::release`]). Switches to the fixed mode when it is not on.
    pub fn set_fermi_level(&mut self, ef_ev: f64, catalogue: &ChromophoreCatalogue) {
        let Some(gap) = catalogue
            .host(&self.host_id)
            .and_then(|h| h.fermi.as_ref())
            .map(|f| f.band_gap_ev)
        else {
            return;
        };
        if !ef_ev.is_finite() || self.recipe().is_none_or(|r| r.fermi.is_none()) {
            return;
        }
        self.change_recipe(UndoStep::Drag, RefusedAction::Edit, catalogue, |recipe| {
            if let Some(input) = recipe.fermi.as_mut() {
                input.mode = FermiMode::Fixed {
                    ef_ev: ef_ev.clamp(0.0, gap),
                };
            }
        });
    }

    /// A drag step of the total-amount slider (position `0..=1` on a log scale up to the sum of
    /// the items' maxima): every item keeps its share and the total in ppma of all atoms moves
    /// there (see [`Self::release`]).
    pub fn set_total_pos(&mut self, pos: f64, catalogue: &ChromophoreCatalogue) {
        let Some(host) = catalogue.host(&self.host_id) else {
            return;
        };
        let Some(recipe) = self.recipe().filter(|r| r.fermi.is_some()) else {
            return;
        };
        let parts: Vec<(String, f64, f64)> = recipe
            .entries
            .iter()
            .map(|e| {
                let size = share_unit_size(host, &e.id, true);
                (e.id.clone(), e.amount / size, size)
            })
            .collect();
        let total: f64 = parts.iter().map(|p| p.1).sum();
        if total <= 0.0 {
            return;
        }
        let max_total = total_max_ppma(host, recipe);
        if max_total <= 0.0 || !pos.is_finite() {
            return;
        }
        let target = pos_to_amount(pos, max_total).max(LOG_SPAN * max_total);
        let scale = target / total;
        self.change_recipe(UndoStep::Drag, RefusedAction::Total, catalogue, |recipe| {
            for (id, ppma, size) in parts {
                if ppma > 0.0 {
                    recipe.set_amount(&id, ppma * scale * size);
                }
            }
        });
    }

    /// Re-resolves the recipe with the current catalogue data (the "update to current data"
    /// action; undoable, never silent).
    pub fn update_data(&mut self, catalogue: &ChromophoreCatalogue) {
        if self.recipe().is_none() {
            return;
        }
        self.change_recipe(UndoStep::Whole, RefusedAction::Update, catalogue, |_| {});
    }
}
