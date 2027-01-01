use super::PhysicsState;
use pleochroma::optics::chromophore::ColorRecipe;
use pleochroma_cut_core::material::ColorModeError;

impl PhysicsState {
    // ---- save / dirty ----

    /// Whether the physics state differs from what the dialog opened with: the mode, or the
    /// recipe (a pristine auto-created blank recipe on a material that had none does not count).
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        if self.asks.fantasy_picked {
            return true;
        }
        if self.mode.active != self.baseline.active {
            return true;
        }
        match (&self.mode.last_recipe, &self.baseline.last_recipe) {
            (Some(a), Some(b)) => a != b,
            (None, None) => false,
            (Some(a), None) => !(a.entries.is_empty() && a.treatments.is_empty()),
            (None, Some(_)) => true,
        }
    }

    /// The JSON a save of this dialog stands for: both payloads, `""` for a material that never
    /// had a recipe and is still plain fantasy. Fantasy-active saves keep the recipe.
    ///
    /// A dialog still exactly as opened over a stored recipe hands the stored text back
    /// verbatim: re-serialising it could change the last digit of an amount, and opening and
    /// saving without a change must not rewrite the material.
    ///
    /// A mode that cannot be stored (a number that is not finite) gives the text the dialog was
    /// opened with here and `PhysicsView::mode_error` says why: a save asks
    /// [`Self::try_mode_json`].
    #[cfg(test)]
    #[must_use]
    pub fn mode_json(&self) -> String {
        self.try_mode_json()
            .unwrap_or_else(|_| self.opened_json.clone())
    }

    /// The JSON a save writes, or the reason it cannot.
    ///
    /// # Errors
    ///
    /// The [`ColorModeError`] of the mode when it cannot be stored.
    pub fn try_mode_json(&self) -> Result<String, ColorModeError> {
        if self.is_untouched_stored_recipe() {
            return Ok(self.opened_json.clone());
        }
        let blank = |r: &ColorRecipe| r.entries.is_empty() && r.treatments.is_empty();
        match (&self.mode.last_recipe, self.is_physics()) {
            // A Physics selection without a recipe saves the color it still renders.
            (None, _) if self.is_physics() || self.asks.fantasy_picked => {
                let mut fantasy = self.mode.clone();
                fantasy.switch_to_fantasy();
                fantasy.try_to_json()
            }
            // A free fantasy pick lives only in the payload.
            _ if self.asks.fantasy_picked => self.mode.try_to_json(),
            (None, _) => Ok(String::new()),
            (Some(r), false) if self.baseline.last_recipe.is_none() && blank(r) => {
                Ok(String::new())
            }
            _ => self.mode.try_to_json(),
        }
    }

    /// The dialog opened over a stored recipe and nothing has changed since (not the mode, the
    /// recipe or the fantasy color).
    fn is_untouched_stored_recipe(&self) -> bool {
        !self.asks.fantasy_picked
            && !self.opened_json.is_empty()
            && self.mode.last_recipe.is_some()
            && self.mode == self.baseline
    }
}
