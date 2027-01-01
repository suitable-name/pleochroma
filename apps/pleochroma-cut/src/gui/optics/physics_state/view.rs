use super::{
    AddOptionView, COLOR_CHANGE_DELTA_E, DisplayFlags, EditFlags, FoundView, HostFlags,
    PhysicsState, PhysicsView, REACHABLE_DELTA_E, RowView, SolveKind, SolveSummary, TreatmentView,
    WARN_DELTA_E, amount_to_pos, default_reference_path_mm, fill_glow, format_amount, growth_view,
    host_banner, impossible_reason_in, is_estimated_confidence, item_sources, item_unit,
    mode_swatches, offered_elements, path_hint, recipe_label, same_items, share_units, tier_label,
    treatment_hint, unit_label, valid_treatments,
};
use crate::gui::optics::element_names::{add_label, item_label};
use pleochroma::{
    color::body_color::{Illuminant, body_colors, delta_e_2000},
    optics::chromophore::{ChromophoreCatalogue, ColorRecipe, HostData, fermi},
};
use pleochroma_editor::material_editor::color_refusal;
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub(super) struct ViewCache {
    color: Option<(
        super::ColorMode,
        bool,
        Result<String, super::ColorModeError>,
    )>,
    chemistry: Option<(ColorRecipe, Chemistry)>,
    texts: Option<HostTexts>,
    #[cfg(test)]
    source_texts: usize,
    #[cfg(test)]
    serializations: usize,
    #[cfg(test)]
    neutrality_solves: usize,
    #[cfg(test)]
    treatment_passes: usize,
}

/// The texts that depend only on the host: its banner and, per id, the confidence and sources.
#[derive(Debug)]
struct HostTexts {
    host_id: String,
    banner: Option<String>,
    sources: BTreeMap<String, (String, String)>,
}

impl HostTexts {
    /// The entry of `host` in `slot`; another host replaces the whole entry.
    fn of<'a>(slot: &'a mut Option<Self>, host: &HostData) -> &'a mut Self {
        if slot.as_ref().is_some_and(|texts| texts.host_id != host.id) {
            *slot = None;
        }
        slot.get_or_insert_with(|| Self {
            host_id: host.id.clone(),
            banner: host_banner(host),
            sources: BTreeMap::new(),
        })
    }
}

#[derive(Debug, Clone)]
struct Chemistry {
    split: fermi::Split,
    growth: Option<fermi::FermiState>,
    treatments: Vec<TreatmentView>,
}

impl Chemistry {
    fn new(catalogue: &ChromophoreCatalogue, host: &HostData, recipe: &ColorRecipe) -> Self {
        let growth = fermi::recipe_state(catalogue, recipe);
        let split = growth.as_ref().map_or_else(
            || fermi::recipe_split(host, recipe),
            |state| state.split.clone(),
        );
        let treatments = valid_treatments(catalogue, recipe)
            .into_iter()
            .map(|treatment| TreatmentView {
                id: treatment.id.clone(),
                name: treatment.name.clone(),
                conditions: recipe
                    .fermi
                    .and_then(|_| treatment_hint(treatment))
                    .unwrap_or_else(|| treatment.conditions.clone()),
                active: recipe.treatments.contains(&treatment.id),
            })
            .collect();
        Self {
            split,
            growth,
            treatments,
        }
    }
}

impl PhysicsState {
    fn view_color(&self) -> Result<String, super::ColorModeError> {
        let mut cache = self.view_cache.borrow_mut();
        if let Some((mode, picked, text)) = &cache.color
            && mode == &self.mode
            && *picked == self.asks.fantasy_picked
        {
            return text.clone();
        }
        let text = self.try_mode_json();
        #[cfg(test)]
        {
            cache.serializations += 1;
        }
        cache.color = Some((self.mode.clone(), self.asks.fantasy_picked, text.clone()));
        text
    }

    fn view_chemistry(
        &self,
        catalogue: &ChromophoreCatalogue,
        host: &HostData,
        recipe: &ColorRecipe,
    ) -> Chemistry {
        if !std::ptr::eq(catalogue, ChromophoreCatalogue::global()) {
            return Chemistry::new(catalogue, host, recipe);
        }
        let mut cache = self.view_cache.borrow_mut();
        if let Some((before, chemistry)) = &cache.chemistry
            && before == recipe
        {
            return chemistry.clone();
        }
        let chemistry = Chemistry::new(catalogue, host, recipe);
        #[cfg(test)]
        {
            cache.neutrality_solves += usize::from(recipe.fermi.is_some() && host.fermi.is_some());
            cache.treatment_passes += 1;
        }
        cache.chemistry = Some((recipe.clone(), chemistry.clone()));
        chemistry
    }

    /// [`host_banner`], kept for the global color data only: a caller may change its own copy.
    fn view_banner(&self, catalogue: &ChromophoreCatalogue, host: &HostData) -> Option<String> {
        if !std::ptr::eq(catalogue, ChromophoreCatalogue::global()) {
            return host_banner(host);
        }
        let mut cache = self.view_cache.borrow_mut();
        HostTexts::of(&mut cache.texts, host).banner.clone()
    }

    /// [`item_sources`], kept like [`Self::view_banner`].
    fn view_sources(
        &self,
        catalogue: &ChromophoreCatalogue,
        host: &HostData,
        id: &str,
    ) -> (String, String) {
        if !std::ptr::eq(catalogue, ChromophoreCatalogue::global()) {
            return item_sources(host, id);
        }
        let mut guard = self.view_cache.borrow_mut();
        let cache = &mut *guard;
        let texts = HostTexts::of(&mut cache.texts, host);
        if let Some(known) = texts.sources.get(id) {
            return known.clone();
        }
        let fresh = item_sources(host, id);
        texts.sources.insert(id.to_string(), fresh.clone());
        #[cfg(test)]
        {
            cache.source_texts += 1;
        }
        fresh
    }

    // ---- view ----

    /// Everything the dialog shows, derived from the state (and the stored resolved bands).
    #[must_use]
    pub fn view(&self, catalogue: &ChromophoreCatalogue) -> PhysicsView {
        let host = catalogue.host(&self.host_id);
        let recipe = self.recipe();
        let mode_error = self.view_color().as_ref().err().map(color_refusal);
        let mut view = PhysicsView {
            active: self.is_physics(),
            edit: EditFlags {
                dirty: self.is_dirty(),
                can_undo: self.history.can_undo(),
                can_redo: self.history.can_redo(),
            },
            mode_error,
            host_index: catalogue
                .hosts
                .iter()
                .position(|h| h.id == self.host_id)
                .unwrap_or(0),
            banner: host.and_then(|host| self.view_banner(catalogue, host)),
            display: DisplayFlags {
                view_fractions: self.view_fractions,
                ..DisplayFlags::default()
            },
            strength: recipe.map_or(1.0, |r| r.strength),
            reference_path_mm: self.reference_path_mm(),
            path_hint: path_hint(self.stone_width_mm),
            solving: self.solving,
            progress_text: self.progress_text(),
            can_stop: self.can_stop(),
            host: HostFlags {
                data_updated: self.mode.data_outdated(catalogue),
                ..HostFlags::default()
            },
            target: self.target.map(|target| target.srgb),
            note_text: self.solve_note(),
            ..PhysicsView::default()
        };
        let Some(host) = host else {
            return view;
        };
        let Some(recipe) = recipe else {
            if let Some(draft) = self
                .is_physics()
                .then(|| self.blank_recipe(&self.host_id, catalogue))
                .flatten()
            {
                let split = fermi::recipe_split(host, &draft);
                Self::fill_options(&mut view, catalogue, host, &draft, &split);
            }
            return view;
        };
        view.host.optics_locked = true;
        let chemistry = self.view_chemistry(catalogue, host, recipe);
        self.fill_rows(&mut view, catalogue, host, recipe, &chemistry.split);
        view.growth = host
            .fermi
            .as_ref()
            .map(|data| growth_view(host, data, recipe, chemistry.growth.as_ref()));
        view.treatments = chemistry.treatments;
        self.fill_colors(&mut view, recipe);
        self.fill_found(&mut view, catalogue, recipe);
        fill_glow(&mut view, catalogue, recipe);
        view
    }

    #[cfg(test)]
    pub(super) fn profile_counts(&self) -> (usize, usize, usize, usize) {
        let cache = self.view_cache.borrow();
        (
            cache.serializations,
            cache.neutrality_solves,
            cache.treatment_passes,
            cache.source_texts,
        )
    }

    #[cfg(test)]
    pub(super) fn clear_cached_view_payloads(&self) {
        let mut cache = self.view_cache.borrow_mut();
        cache.color = None;
        cache.chemistry = None;
        cache.texts = None;
    }

    fn solve_note(&self) -> String {
        if let Some(failure) = &self.failure {
            return failure.sentence();
        }
        if self.solving_kind == Some(SolveKind::InitialFromFantasy) {
            "Fitting your current fantasy color into this host...".to_string()
        } else if self.is_physics()
            && !self.solving
            && self.recipe().is_some_and(|r| r.entries.is_empty())
        {
            "Pure host: add elements or pick a color.".to_string()
        } else {
            String::new()
        }
    }
}

impl PhysicsState {
    /// The recipe rows, the addable items and the valid treatments.
    fn fill_rows(
        &self,
        view: &mut PhysicsView,
        catalogue: &ChromophoreCatalogue,
        host: &HostData,
        recipe: &ColorRecipe,
        split: &fermi::Split,
    ) {
        // Rows.
        let units = share_units(host, recipe);
        let total: f64 = units.iter().map(|(_, u)| u).sum();
        for e in &recipe.entries {
            let unit = item_unit(host, &e.id);
            let max = host.element_conc_max_split(&e.id, split);
            let (confidence, sources) = self.view_sources(catalogue, host, &e.id);
            let share = units
                .iter()
                .find(|(k, _)| *k == e.id)
                .map_or(0.0, |(_, u)| if total > 0.0 { u / total } else { 0.0 });
            let shown = if self.view_fractions {
                e.amount * recipe.strength
            } else {
                e.amount
            };
            view.rows.push(RowView {
                id: e.id.clone(),
                label: catalogue
                    .end_member(&e.id)
                    .map_or_else(|| item_label(&e.id), |m| m.name.clone()),
                amount_text: format_amount(shown, &unit),
                unit: unit_label(&unit),
                slider: amount_to_pos(e.amount, max),
                fraction: share,
                fraction_text: format!("{:.0} %", share * 100.0),
                locked: self.locked.contains(&e.id),
                estimated: is_estimated_confidence(&confidence),
                tier: tier_label(&confidence).unwrap_or_default().to_string(),
                confidence,
                sources,
            });
        }
        Self::fill_options(view, catalogue, host, recipe, split);
    }

    /// The add list: every offered id not in the recipe, impossible ones greyed; an element shows
    /// its full name after the symbol, and a co-dopant of the Fermi model is labeled so and listed
    /// after the dopants.
    fn fill_options(
        view: &mut PhysicsView,
        catalogue: &ChromophoreCatalogue,
        host: &HostData,
        recipe: &ColorRecipe,
        split: &fermi::Split,
    ) {
        let co_dopant = |id: &str| {
            host.fermi
                .as_ref()
                .and_then(|f| f.element(id))
                .is_some_and(|e| e.co_dopant)
        };
        let mut options = Vec::new();
        for id in offered_elements(catalogue, &host.id, Some(recipe)) {
            if recipe.entries.iter().any(|e| e.id == id) {
                continue;
            }
            let reason = impossible_reason_in(host, recipe, &id, split);
            let co = co_dopant(&id);
            let label = catalogue
                .end_member(&id)
                .map_or_else(|| add_label(&id, co), |m| m.name.clone());
            options.push((
                co,
                AddOptionView {
                    label,
                    id,
                    enabled: reason.is_none(),
                    reason: reason.unwrap_or_default(),
                },
            ));
        }
        options.sort_by_key(|(co, _)| *co);
        view.add_options.extend(options.into_iter().map(|(_, o)| o));
    }

    /// The recipes of the last solve, when it found more than one: what each holds, how far it
    /// is from the pick at the recipe's path, and which of them is the recipe.
    fn fill_found(
        &self,
        view: &mut PhysicsView,
        catalogue: &ChromophoreCatalogue,
        recipe: &ColorRecipe,
    ) {
        let Some(target) = self.target.filter(|_| self.found.len() > 1) else {
            return;
        };
        let path = f64::from(recipe.reference_path_mm);
        for found in &self.found {
            let tensor = found.resolved_bands.to_tensor();
            let lab = body_colors(&tensor, path, Illuminant::D65).unpolarised.lab;
            view.found.push(FoundView {
                label: recipe_label(catalogue, found),
                delta_text: format!("\u{394}E {:.1}", delta_e_2000(target.lab, lab)),
                current: same_items(found, recipe),
            });
        }
    }

    /// The swatches (from the stored bands) and the readout against the picked color.
    fn fill_colors(&self, view: &mut PhysicsView, recipe: &ColorRecipe) {
        // Swatches from the stored bands.
        let tensor = recipe.resolved_bands.to_tensor();
        let path = f64::from(recipe.reference_path_mm);
        let d65 = body_colors(&tensor, path, Illuminant::D65);
        let a = body_colors(&tensor, path, Illuminant::Planckian(3200.0));
        let delta_cc = delta_e_2000(d65.unpolarised.lab, a.unpolarised.lab);
        view.color_change_text = if delta_cc > COLOR_CHANGE_DELTA_E {
            format!("color change \u{394}E {delta_cc:.1}")
        } else {
            format!("\u{394}E {delta_cc:.1} between D65 and 3200 K (no color change)")
        };
        view.host.has_beta = d65.beta_ray.is_some();
        view.d65 = Some(mode_swatches(&d65));
        view.a = Some(mode_swatches(&a));
        let stone_path = f64::from(default_reference_path_mm(self.stone_width_mm));
        if self.stone_width_mm > 0.0 && (stone_path - path).abs() > 0.05 {
            view.stone = Some((
                body_colors(&tensor, stone_path, Illuminant::D65)
                    .unpolarised
                    .srgb,
                body_colors(&tensor, stone_path, Illuminant::Planckian(3200.0))
                    .unpolarised
                    .srgb,
            ));
            view.stone_text = format!("Along this stone's path ({stone_path:.1} mm)");
        }
        // The pick.
        if let Some((target, summary)) = self.target.zip(self.summary) {
            let de = delta_e_2000(target.lab, d65.unpolarised.lab);
            view.display.match_warn = de > WARN_DELTA_E;
            view.match_text = if de <= REACHABLE_DELTA_E {
                format!("\u{394}E {de:.1} from your pick (D65)")
            } else {
                format!("\u{394}E {de:.1} from your pick (D65) \u{b7} closest reachable shown")
            };
            match summary {
                SolveSummary { stopped: true, .. } => {
                    view.match_text.push_str(" \u{b7} search stopped");
                }
                SolveSummary { capped: true, .. } => {
                    view.match_text.push_str(" \u{b7} search capped");
                }
                _ => {}
            }
        }
    }
}
