//! Recorded demonstrations for explanatory steps which also ask the learner to act.
//! Every activation is one pointer click or key chord; readbacks never change app state.

use crate::{director::Film, pacing, targets};
use pleochroma_cut::{
    CommandPaletteModel, EditorModel, SolidPreviewModel,
    harness_effects::video_rules::{NAMED_POSES, pose_reached},
    harness_routes::{clear_area, operator::HeldKey, solving::solve},
    harness_support,
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

impl Film<'_> {
    pub(super) fn film_palette_introduction(&mut self) -> Result<(), String> {
        let palette = self.ui.global::<CommandPaletteModel>();
        self.key("Ctrl+K")?;
        if !pacing::wait_real(pacing::START_TIMEOUT, || palette.get_open()) {
            return Err("Ctrl+K did not open the introductory command search".into());
        }
        let search = targets::text_input(&self.view(), "Search Commands")
            .ok_or("introductory Search Commands input is missing")?;
        self.click_and_type(&search, "sv")?;
        if !pacing::wait_real(pacing::START_TIMEOUT, || {
            palette.get_query() == "sv" && palette.get_rows().row_count() > 1
        }) {
            return Err("sv did not produce command search results".into());
        }
        self.hold(pacing::RESULT_HOLD)?;
        let before = palette.get_selected();
        self.key("Down")?;
        if palette.get_selected() == before {
            return Err("Down did not move the palette highlight".into());
        }
        self.hold(pacing::MENU_HOLD)?;
        self.key("Up")?;
        if palette.get_selected() != before {
            return Err("Up did not return the palette highlight".into());
        }
        self.key("Escape")?;
        if !pacing::wait_real(pacing::START_TIMEOUT, || !palette.get_open()) {
            return Err("Escape did not close the introductory command search".into());
        }
        Ok(())
    }

    pub(super) fn film_restore_auto_solve(&mut self) -> Result<(), String> {
        // The chevron of the Solve button opens the choice; pick the recommended 300 ms.
        solve::pick_auto_solve(self, "Auto-Solve 300 ms")?;
        if self.ui.global::<EditorModel>().get_auto_solve_budget_ms() != 300 {
            return Err("Auto-Solve did not read back as 300 ms".into());
        }
        self.hold(pacing::RESULT_HOLD)
    }

    pub(super) fn film_diagram_return_and_undo(&mut self) -> Result<(), String> {
        let solid = self.ui.global::<SolidPreviewModel>();
        let label = match solid.get_diagram_enlarged_panel() {
            0 => "Crown",
            1 => "Pavilion",
            2 => "Profile",
            other => return Err(format!("no enlarged Diagram panel to restore: {other}")),
        };
        let pill = targets::role_label(
            &self.view(),
            label,
            AccessibleRole::Button,
            Some("SolidViewportView"),
        )
        .ok_or("lit Diagram panel pill is missing")?;
        self.click_and_invoke(&pill)?;
        if solid.get_diagram_enlarged_panel() != -1 {
            return Err("the lit Diagram pill did not restore all three panels".into());
        }
        self.hold(pacing::RESULT_HOLD)?;
        // Focus the table before the global undo chord; a focused form field would
        // consume Ctrl+Z as a text edit instead of undoing the handle drag.
        let row = usize::try_from(self.film_select_tier("Crown Main")?)
            .map_err(|_| "Crown Main has no row")?;
        let editor = self.ui.global::<EditorModel>();
        let before = editor
            .get_tiers()
            .row_data(row)
            .ok_or("Crown Main disappeared")?
            .angle_full;
        self.key("Ctrl+Z")?;
        if !pacing::wait_real(pacing::START_TIMEOUT, || {
            editor
                .get_tiers()
                .row_data(row)
                .is_some_and(|r| r.angle_full != before)
        }) {
            return Err("Ctrl+Z did not undo the Diagram angle change".into());
        }
        self.hold(pacing::RESULT_HOLD)
    }

    /// Presses the camera pose button `label`: its own button on a wide picture, otherwise the
    /// row of the toolbar's View menu, which opens first.
    fn click_camera_pose(&mut self, label: &str) -> Result<(), String> {
        let direct = targets::role_label(
            &self.view(),
            label,
            AccessibleRole::Button,
            Some("SolidViewportView"),
        );
        let button = if let Some(button) = direct {
            button
        } else {
            let menu = targets::role_label(
                &self.view(),
                "View",
                AccessibleRole::Button,
                Some("SolidViewportView"),
            )
            .ok_or_else(|| format!("the {label} button and the View menu are missing"))?;
            self.click_and_invoke(&menu)?;
            self.hold(pacing::MENU_HOLD)?;
            targets::role_label(
                &self.view(),
                label,
                AccessibleRole::Button,
                Some("SolidViewportView"),
            )
            .ok_or_else(|| format!("the View menu has no {label} row"))?
        };
        self.click_and_invoke(&button)
    }

    /// Presses each camera button the step names and checks the pose it gives.
    fn film_camera_poses(&mut self) -> Result<(), String> {
        for (label, wanted) in NAMED_POSES {
            let before = harness_support::camera_pose();
            let start = self.settlement_start();
            self.click_camera_pose(label)?;
            let pose = harness_support::camera_pose();
            if !pose_reached(pose, wanted(before)) {
                return Err(format!("the {label} button left the camera at {pose:?}"));
            }
            self.settle_solve_and_render(start, crate::settle_rules::SettleNeed::Observe)?;
            self.hold(pacing::RESULT_HOLD)?;
        }
        Ok(())
    }

    /// Opens the card of all the gestures with its button and closes it again.
    fn film_gestures_card(&mut self) -> Result<(), String> {
        let find = |film: &Self| {
            targets::role_label(
                &film.view(),
                "Gestures",
                AccessibleRole::Button,
                Some("SolidViewportToolbar"),
            )
            .ok_or("the Gestures button is not on screen")
        };
        let checked = |spot: &targets::Spot| {
            spot.handle
                .as_ref()
                .and_then(uiprobe::ElementHandle::accessible_checked)
        };
        let button = find(self)?;
        self.click_and_invoke(&button)?;
        let button = find(self)?;
        if checked(&button) != Some(true) {
            return Err("the Gestures button did not open its card".into());
        }
        self.hold(pacing::RESULT_HOLD)?;
        self.click_and_invoke(&button)?;
        if checked(&find(self)?) != Some(false) {
            return Err("the Gestures button did not close its card".into());
        }
        Ok(())
    }

    /// Films the mouse on the Path-Traced picture: a drag turns the camera, the wheel zooms, a
    /// Shift-drag moves the light only, the Gestures card opens and the camera buttons set their
    /// poses.
    pub(super) fn film_traced_mouse_controls(&mut self) -> Result<(), String> {
        // Shift-drag and right-drag move the light in the traced views only.
        self.film_view_mode(1)?;
        let turn = clear_area::drag_start(self.ui, (70.0, 20.0))?;
        let before = harness_support::camera_pose();
        let frame_before_turn = self.settlement_start();
        self.gesture(turn, (turn.0 + 70.0, turn.1 + 20.0), None)?;
        let orbited = harness_support::camera_pose();
        if (orbited.0 - before.0).abs() < 0.01 && (orbited.1 - before.1).abs() < 0.01 {
            return Err("the drag on the traced picture did not turn the camera".into());
        }
        self.settle_solve_and_render(frame_before_turn, crate::settle_rules::SettleNeed::Render)?;
        self.hold(pacing::RESULT_HOLD)?;
        self.uncover(turn)?;
        let zoom = self.settlement_start();
        self.rec.scroll_at(self.ui.window(), turn, -120.0)?;
        if (harness_support::camera_pose().2 - orbited.2).abs() < 0.01 {
            return Err("the wheel on the traced picture did not zoom the camera".into());
        }
        self.settle_solve_and_render(zoom, crate::settle_rules::SettleNeed::Render)?;
        self.hold(pacing::RESULT_HOLD)?;
        let camera_before_light = harness_support::camera_pose();
        let light_before = harness_support::light_pose();
        let aim = clear_area::drag_start(self.ui, (50.0, -15.0))?;
        let frame_before_aim = self.settlement_start();
        self.gesture(aim, (aim.0 + 50.0, aim.1 - 15.0), Some(HeldKey::Shift))?;
        let light_after = harness_support::light_pose();
        if (light_after.0 - light_before.0).abs() < 0.01
            || harness_support::camera_pose() != camera_before_light
        {
            return Err("Shift-drag did not move only the light of the traced picture".into());
        }
        self.settle_solve_and_render(frame_before_aim, crate::settle_rules::SettleNeed::Render)?;
        self.hold(pacing::RESULT_HOLD)?;
        self.film_gestures_card()?;
        self.film_camera_poses()?;
        // Reset Camera also restores the light, whose defaults are exposed in the UI.
        let light = harness_support::light_pose();
        let settings = self.ui.global::<pleochroma_cut::SettingsModel>();
        if (light.0 - settings.get_light_yaw_deg().to_radians()).abs() > 0.001
            || (light.1 - settings.get_light_pitch_deg().to_radians()).abs() > 0.001
            || (light.0 - light_after.0).abs() < 0.01
        {
            return Err("Reset Camera did not restore the light direction".into());
        }
        Ok(())
    }
}
