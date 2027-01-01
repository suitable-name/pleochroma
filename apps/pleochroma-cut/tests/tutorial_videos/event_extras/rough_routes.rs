//! What the video adds around the shared routes (the library search before the Rough Planner
//! opens, the captions of the planner and the Color Pattern window) and the filmed
//! demonstration of the rough form on a reading step.

use crate::{debug_log::debug_check, director::Film, pacing, targets};
use pleochroma_cut::{
    RoughPlanModel,
    harness_routes::{
        control::Control,
        operator::Operator,
        planner::{STEPS, model_block, open_step},
        scroll,
    },
    harness_support::{self, SecondaryWindow},
};
use pleochroma_editor::guide::viewing_events::{
    PATTERN_EDITOR_OPENED, PATTERN_SAVED, PATTERN_WATERMELON_SAVED, ROUGH_PLAN_FINISHED,
    ROUGH_PLANNER_OPENED,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

fn finite_dimension(value: &str, label: &str) -> Result<f64, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|dimension| dimension.is_finite() && *dimension > 0.0)
        .ok_or_else(|| format!("{label} is not a finite positive dimension: {value:?}"))
}

/// The control `label` of role `role` in the planner's window.
const fn in_planner(label: &str, role: AccessibleRole) -> Control<'_> {
    Control::named(label)
        .role(role)
        .in_window(SecondaryWindow::RoughPlanner)
}

impl Film<'_> {
    /// What has to happen on screen before the shared route of the event `name`.
    pub(crate) fn film_before_route(&mut self, name: &str) -> Result<(), String> {
        // The floating guide panel may lie over the side panel these routes work in.
        if ["stone_", "crystal_", "lighting_", "design_lighting_"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
        {
            self.clear_guide_off_side_panel()?;
        }
        if name == ROUGH_PLANNER_OPENED && harness_support::rough_planner_window().is_none() {
            self.narrow_library_for_rough_plan()?;
        }
        // The lesson's plan uses the block and the three cuts the reading step filmed.
        if name == ROUGH_PLAN_FINISHED && self.id == "library-rough-planner" {
            let rough =
                harness_support::rough_planner_window().ok_or("Rough Planner window is missing")?;
            let model = rough.global::<RoughPlanModel>();
            if model.get_base_kind() != 0 || model.get_cuts().row_count() != 3 {
                return Err(format!(
                    "Plan requires the modeled block rough and its three filmed cuts: base={}, cuts={}",
                    model.get_base_kind(),
                    model.get_cuts().row_count()
                ));
            }
        }
        Ok(())
    }

    /// What the video shows or checks after the shared route of the event `name`.
    pub(crate) fn film_after_route(&mut self, name: &str) -> Result<(), String> {
        if name == ROUGH_PLANNER_OPENED {
            self.hold(Duration::from_millis(220))?;
            self.rec.chapter("Rough Planner");
            self.rec.caption("Model the rough and plan a layout.");
        }
        if name == PATTERN_EDITOR_OPENED {
            self.rec.chapter("Color Pattern");
            self.rec.caption(if self.id == "viewing-color-pattern" {
                "Give the material zones of different colors."
            } else {
                "Color the zones of the stone from its color variants."
            });
        }
        if name == PATTERN_SAVED || name == PATTERN_WATERMELON_SAVED {
            self.rec.caption("");
        }
        Ok(())
    }

    /// Films the rough form on the reading step: the block, its weighed carat, Fit to Weight and
    /// three cuts.
    pub(crate) fn film_rough_model(&mut self) -> Result<(), String> {
        model_block(self)?;
        self.hold(pacing::RESULT_HOLD)?;
        self.film_rough_weight()
    }

    /// Films typing the weighed carat and fitting the rough to it.
    fn film_rough_weight(&mut self) -> Result<(), String> {
        let rough =
            harness_support::rough_planner_window().ok_or("Rough Planner window is missing")?;
        let model = rough.global::<RoughPlanModel>();
        scroll::type_into(
            self,
            in_planner("Carat (ct)", AccessibleRole::TextInput),
            STEPS,
            "8.00",
        )?;
        self.keys_in(Some(SecondaryWindow::RoughPlanner), "Return")?;
        debug_check("weighed Carat", &"8.00", &model.get_weighed_ct());
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
            model.get_weighed_ct().as_str() == "8.00"
                && model.get_weight_check_level() > 0
                && !model.get_weight_check_text().is_empty()
        }) {
            return Err(format!(
                "weighed Carat did not produce a weight check: weighed={:?}, level={}, text={:?}",
                model.get_weighed_ct(),
                model.get_weight_check_level(),
                model.get_weight_check_text()
            ));
        }
        self.hold(pacing::RESULT_HOLD)?;

        let before_fit = [
            finite_dimension(model.get_rough_x().as_str(), "Rough X")?,
            finite_dimension(model.get_rough_y().as_str(), "Rough Y")?,
            finite_dimension(model.get_rough_z().as_str(), "Rough Z")?,
        ];
        scroll::press(
            self,
            in_planner("Fit to Weight", AccessibleRole::Button),
            STEPS,
        )?;
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
            let dimensions = [
                model.get_rough_x(),
                model.get_rough_y(),
                model.get_rough_z(),
            ];
            let changed = dimensions.iter().zip(before_fit).any(|(value, before)| {
                value
                    .parse::<f64>()
                    .is_ok_and(|after| (after - before).abs() > 1.0e-5)
            });
            changed
                && dimensions
                    .iter()
                    .all(|value| finite_dimension(value.as_str(), "rough").is_ok())
                && model.get_model_error().is_empty()
                && model
                    .get_weighed_ct()
                    .parse::<f64>()
                    .is_ok_and(|ct| (ct - 8.0).abs() <= 0.01)
        }) {
            debug_check("fitted weighed_ct", &"8.00", &model.get_weighed_ct());
            debug_check("fitted check level", &0, &model.get_weight_check_level());
            return Err(format!(
                "Fit to Weight did not change finite dimensions and keep the weighed Carat at 8.00: x={:?}, y={:?}, z={:?}, weighed={:?}, level={}, text={:?}, error={:?}",
                model.get_rough_x(),
                model.get_rough_y(),
                model.get_rough_z(),
                model.get_weighed_ct(),
                model.get_weight_check_level(),
                model.get_weight_check_text(),
                model.get_model_error()
            ));
        }
        self.hold(pacing::RESULT_HOLD)?;
        self.film_rough_cuts()
    }

    /// Films adding an edge, a corner and a face cut in the Shape Cuts step.
    fn film_rough_cuts(&mut self) -> Result<(), String> {
        let rough =
            harness_support::rough_planner_window().ok_or("Rough Planner window is missing")?;
        let model = rough.global::<RoughPlanModel>();
        // The cut buttons are in the Shape Cuts step.
        open_step(self, 2)?;
        for (kind, label) in [(0, "+Edge"), (1, "+Corner"), (2, "+Face")] {
            let before = model.get_cuts().row_count();
            scroll::press(self, in_planner(label, AccessibleRole::Button), STEPS)?;
            if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
                model.get_cuts().row_count() == before + 1
                    && model
                        .get_cuts()
                        .row_data(before)
                        .is_some_and(|row| row.kind == kind && row.error.is_empty())
            }) {
                return Err(format!(
                    "{label} did not add a valid rough cut: count={}, error={:?}",
                    model.get_cuts().row_count(),
                    model.get_model_error()
                ));
            }
            self.hold(pacing::RESULT_HOLD)?;
        }
        Ok(())
    }

    fn narrow_library_for_rough_plan(&mut self) -> Result<(), String> {
        let library = self.ui.global::<pleochroma_cut::LibraryModel>();
        if self.ui.get_active_tab() != 0 {
            let tab = targets::design_pill(&self.view())
                .ok_or("Design place is missing before library search")?;
            self.click_and_invoke(&tab)?;
        }
        if library.get_panel_collapsed() {
            let show = targets::show_library_button(&self.view())
                .ok_or("Show Library button is missing before rough planning")?;
            self.click_and_invoke(&show)?;
        }
        if !library.get_search_text().is_empty()
            && let Some(clear) =
                targets::role_label(&self.view(), "Clear the Search", AccessibleRole::Button, None)
        {
            self.click_and_invoke(&clear)?;
            if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
                library.get_search_text().is_empty() && library.get_matched_count() > 0
            }) {
                return Err(
                    "Library search did not clear before narrowing for Rough Planner".into(),
                );
            }
        }
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || library.get_matched_count() > 0) {
            return Err(
                "Library did not finish listing candidates before Rough Planner search".into(),
            );
        }
        let listed = library.get_diagram_list();
        let total = usize::try_from(library.get_matched_count()).unwrap_or_default();
        let first = listed
            .row_data(0)
            .ok_or("Library has no design to narrow for Rough Planner")?;
        let title = first.title.to_string();
        // The search matches the title or the designer, so the prefix is chosen by that rule over
        // the listed rows, not by the titles against the full result total.
        let rows: Vec<(String, String)> = listed
            .iter()
            .map(|row| (row.title.to_string(), row.designer.to_string()))
            .collect();
        let query = crate::routes::library_search_query::shortening_query(&title, &rows)
            .ok_or_else(|| {
                format!("Library search cannot narrow {total} listed designs with the first title")
            })?;
        let search = targets::text_input(&self.view(), "Search the Library")
            .ok_or("Search the Library input is missing")?;
        let receipt = crate::routes::library_receipt(&library);
        self.click_and_type(&search, &query)?;
        debug_check("Library search text", &query, &library.get_search_text());
        if library.get_search_text().as_str() != query {
            return Err(format!(
                "Library search did not read back {query:?}: {:?}",
                library.get_search_text()
            ));
        }
        // The query has landed when the list is the exact page the library file gives for it,
        // and it is shorter than before.
        crate::routes::wait_narrowed_page(&library, receipt, total)
            .map_err(|why| format!("Library search {query:?}: {why}"))?;
        self.hold(Duration::from_millis(220))
    }
}
