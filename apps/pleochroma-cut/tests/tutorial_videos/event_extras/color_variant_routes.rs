//! Filmed steps of the two color variant lessons (`materials-color-variants` and
//! `materials-zone-colors-from-variants`).
//!
//! Every step of these lessons is listed for this file (`pure_tables::MODULE_SCRIPTED`).
//! `Film::explicit_script` first works a reading step that the table of
//! `harness_lessons::reading` names, and asks `handles_color_variants` after that.
//! What a step waits for is done by the shared routes (`harness_routes::materials`); only the reading step that shows the Material
//! Editor's Color Variants section is worked here, which waits for nothing.

use crate::{director::Film, pacing, targets};
use pleochroma_cut::{
    ViewportModel,
    harness_routes::{materials::SAVED_VARIANT, table::Key},
};
use pleochroma_editor::guide::viewing_events::{
    PATTERN_EDITOR_OPENED, PATTERN_SAVED, PATTERN_TEMPLATE_PICKED,
};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The lessons this file routes.
const LESSONS: [&str; 2] = [
    "materials-color-variants",
    "materials-zone-colors-from-variants",
];

/// How many wheel turns a control may need to scroll into view in the Material Editor.
const SCROLL_TRIES: usize = 24;

/// Whether this module routes the lesson `id`.
pub fn handles(id: &str) -> bool {
    LESSONS.contains(&id)
}

impl Film<'_> {
    /// Films step `step` (from 0) of the color variant lesson the film is of.
    pub(crate) fn film_color_variants(&mut self, step: usize) -> Result<(), String> {
        let id = self.id.clone();
        match (id.as_str(), step) {
            // Color Variants: the Body Color tiles, the color editor and the Material Editor.
            ("materials-color-variants", 1) => self.film_material("Sapphire"),
            ("materials-color-variants", 2) => {
                self.film_shared_step(Key::Goal("a color variant chosen"), step)
            }
            ("materials-color-variants", 3) | ("materials-zone-colors-from-variants", 5) => {
                self.film_view_mode(1)
            }
            ("materials-color-variants", 4) => {
                self.film_shared_step(Key::Goal("a Custom Color applied"), step)
            }
            ("materials-color-variants", 5) => {
                self.film_shared_step(Key::Goal("a saved variant on the design"), step)
            }
            ("materials-color-variants", 6) => self.show_color_variants_section(),
            // Zone Colors From Variants: the stone's Color Pattern window.
            ("materials-zone-colors-from-variants", 1) => self.film_material("Tourmaline"),
            ("materials-zone-colors-from-variants", 2) => {
                self.drive_event(step, PATTERN_EDITOR_OPENED)
            }
            ("materials-zone-colors-from-variants", 3) => {
                self.drive_event(step, PATTERN_TEMPLATE_PICKED)
            }
            ("materials-zone-colors-from-variants", 4) => {
                self.drive_event(step, PATTERN_SAVED)?;
                self.run_shared(Key::Goal("a zone colored from a variant"), step)?;
                self.wait_stone_step_done("the zone colors")
            }
            _ => Err(format!(
                "no color variant route for step {} of {id}",
                step + 1
            )),
        }
    }

    /// Clicks the Stone tab button called `label`.
    fn press_stone_button(&mut self, label: &str) -> Result<(), String> {
        let button = self.stone_control(label, |view| {
            targets::role_label(view, label, AccessibleRole::Button, Some("ParametersPanel"))
        })?;
        self.click_and_invoke(&button)?;
        self.hold(pacing::RESULT_HOLD)
    }

    /// Step 7: the Material Editor, scrolled to its Color Variants section, then Cancel.
    fn show_color_variants_section(&mut self) -> Result<(), String> {
        let editor = self.ui.global::<ViewportModel>();
        // New/Edit Material... is an item of the identity card's "..." menu.
        self.press_stone_button("Material Menu")?;
        let open = self.stone_control("New/Edit Material...", |view| {
            targets::role_label(
                view,
                "New/Edit Material...",
                AccessibleRole::Button,
                Some("ParametersPanel"),
            )
        })?;
        self.click_and_invoke(&open)?;
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || editor.get_material_editor_open()) {
            return Err("Material Editor did not open".into());
        }
        // The section's Material list is the first control that is always there.
        let label = "Material of the Color Variants";
        self.scroll_material_editor_to(label)?;
        self.hold(pacing::RESULT_HOLD)?;
        // The rows of the material sit below the list: one more turn brings them into view.
        // The step is about the row the learner saved ("Saved by you", after the built-ins):
        // turn the wheel until that row is fully in view.
        let mut shown = false;
        for _ in 0..SCROLL_TRIES {
            let (viewport, target) = self.material_scroll_target()?;
            let view = self.view();
            if let Some(spot) =
                targets::run_label_start_in(&view, "MaterialEditorDialog", SAVED_VARIANT)
                && let Some(clipped) = spot.clipped_to(&viewport, view.size)
                && (clipped.h - spot.h).abs() < 0.5
            {
                shown = true;
                break;
            }
            self.wheel_over(&target, -90.0)?;
            self.hold(Duration::from_millis(100))?;
        }
        if !shown {
            // The step is about this row: a recording without it shows nothing of the lesson.
            return Err(format!(
                "the saved variant row {SAVED_VARIANT:?} did not scroll into view in the Material Editor"
            ));
        }
        self.hold(pacing::RESULT_HOLD)?;
        let cancel = self.scoped_button("MaterialEditorDialog", "Cancel")?;
        self.click_and_invoke(&cancel)?;
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || !editor.get_material_editor_open()) {
            return Err("Cancel did not close the Material Editor".into());
        }
        Ok(())
    }

    /// Turns the wheel over the Material Editor until the control labelled `label` is fully in
    /// view.
    fn scroll_material_editor_to(&mut self, label: &str) -> Result<(), String> {
        for _ in 0..SCROLL_TRIES {
            let (viewport, target) = self.material_scroll_target()?;
            let view = self.view();
            let found = targets::run_label_in(&view, "MaterialEditorDialog", label);
            if let Some(spot) = &found
                && let Some(clipped) = spot.clipped_to(&viewport, view.size)
                && (clipped.h - spot.h).abs() < 0.5
                && (clipped.w - spot.w).abs() < 0.5
            {
                return Ok(());
            }
            // Scroll down while the control is below the viewport or unknown, up when above it.
            let wheel = match &found {
                Some(spot) if spot.y < viewport.y => 90.0,
                _ => -90.0,
            };
            self.wheel_over(&target, wheel)?;
            self.hold(Duration::from_millis(100))?;
        }
        Err(format!(
            "Material Editor control {label:?} did not scroll into view"
        ))
    }
}
