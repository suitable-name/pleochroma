//! The help lessons' routes: the manual search and the anchor explainer.

use crate::{director::Film, pacing, support::WindowView, targets};
use pleochroma_cut::{
    EditorModel, HelpModel,
    harness_support::{self, SecondaryWindow},
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

impl Film<'_> {
    pub(crate) fn film_manual_search(&mut self) -> Result<(), String> {
        self.attach_window(SecondaryWindow::Help)?;
        let help = harness_support::help_window().ok_or("Help window disappeared")?;
        let view = WindowView::of("HelpWindow", &help);
        let field = targets::text_input(&view, "Search the Manual")
            .ok_or("Search the Manual field is missing")?;
        self.click_in_window(SecondaryWindow::Help, &field)?;
        self.rec
            .press_keys(help.window(), "Ctrl+A")
            .map_err(|e| format!("manual search Ctrl+A: {e:?}"))?;
        self.rec
            .press_keys(help.window(), "Backspace")
            .map_err(|e| format!("manual search Backspace: {e:?}"))?;
        self.rec
            .type_text(help.window(), "mast", pacing::KEY_HOLD)?;
        self.hold(Duration::from_millis(220))?;
        let model = help.global::<HelpModel>();
        if model.get_search_text() != "mast" {
            return Err(format!(
                "manual search readback mismatch: {:?}",
                model.get_search_text()
            ));
        }
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
            model.get_searching() && model.get_hits().row_count() > 0
        }) {
            return Err(format!(
                "manual search for mast produced no results: searching={}, count={}",
                model.get_searching(),
                model.get_hits().row_count()
            ));
        }
        let hit = model
            .get_hits()
            .row_data(0)
            .ok_or("manual search result disappeared")?;
        let expected_title = hit.chapter.to_string();
        let expected_topic = hit.topic.to_string();
        let label = if hit.section.is_empty() {
            hit.chapter.to_string()
        } else {
            format!("{}, {}", hit.chapter, hit.section)
        };
        self.hold(pacing::RESULT_HOLD)?;
        let hit = targets::role_label(
            &WindowView::of("HelpWindow", &help),
            &label,
            uiprobe::AccessibleRole::Button,
            None,
        )
        .ok_or_else(|| format!("manual result {label:?} is not visible"))?;
        self.click_in_window(SecondaryWindow::Help, &hit)?;
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
            !model.get_searching()
                && model.get_chapter_title().as_str() == expected_title.as_str()
                && !model.get_scroll_pending()
                && (0..model.get_nav().row_count()).any(|index| {
                    model.get_nav().row_data(index).is_some_and(|row| {
                        row.current && row.topic.as_str() == expected_topic.as_str()
                    })
                })
        }) {
            return Err(format!(
                "clicking manual result {label:?} did not navigate to topic {expected_topic:?}; title={:?}, searching={}, scroll_pending={}",
                model.get_chapter_title(),
                model.get_searching(),
                model.get_scroll_pending(),
            ));
        }
        self.hold(pacing::RESULT_HOLD)
    }

    /// Dismiss the filmed anchor explanation with its visible primary button before
    /// subsequent lesson actions can be blocked by the modal overlay.
    pub(crate) fn film_dismiss_anchor_explainer(&mut self) -> Result<(), String> {
        let model = self.ui.global::<EditorModel>();
        if !model.get_anchor_explainer_open() {
            return Ok(());
        }
        let got_it = targets::role_label(
            &self.view(),
            "Got It",
            uiprobe::AccessibleRole::Button,
            Some("AnchorExplainer"),
        )
        .ok_or("AnchorExplainer is open but its Got It button is not visible")?;
        self.click_and_invoke(&got_it)?;
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || !model.get_anchor_explainer_open()) {
            return Err("AnchorExplainer Got It activation did not close the modal".into());
        }
        self.hold(pacing::RESULT_HOLD)
    }
}
