//! Visible widget routes for the concave tier form: the Tool Shape tiles and the add or edit flow.

use crate::{
    debug_log::{self, debug_check},
    director::Film,
    pacing,
    settle_rules::{ConcaveStep, DIAMETER_FIELD, concave_steps},
    support::app::pump,
    targets,
};
use pleochroma_cut::{EditorModel, GuideModel};
use pleochroma_cut_core::design::{ConcaveTier, ToolMotion};
use pleochroma_editor::{guide::ConcaveEntry, loading::concave_tier_form_fields};
use slint::ComponentHandle;
use std::time::Duration;

impl Film<'_> {
    /// Clicks the Tool Shape tile of the tool coded `tool` (CYL, CON, CIR, DSC or SPH) and
    /// requires it to read as picked.
    fn choose_concave_tool(&mut self, tool: &str) -> Result<(), String> {
        const TOOLS: [&str; 5] = [
            "Cylinder (CYL)",
            "Cone (CON)",
            "Circle (CIR)",
            "Disc (DSC)",
            "Sphere (SPH)",
        ];
        let tool_index = match tool {
            "CYL" => 0,
            "CON" => 1,
            "CIR" => 2,
            "DSC" => 3,
            "SPH" => 4,
            _ => return Err(format!("unknown concave tool {tool:?}")),
        };
        // The tiles sit under `if concave_loaded`, so they exist only once the concave form has
        // loaded after the click that chose it; wait for the group to be there and enabled.
        let ready = pacing::wait_real(Duration::from_secs(3), || {
            self.inspector_label_state("Tool Shape") == Some(true)
        });
        let ed = self.ui.global::<EditorModel>();
        let expected = TOOLS[tool_index];
        // Each tool is a tile that reads as a radio button with the tool's full name.
        let Some(tile) =
            self.inspector_form_control(expected, uiprobe::AccessibleRole::RadioButton)?
        else {
            let why = if ready {
                "present but not revealed by scrolling"
            } else {
                "never loaded in 3 s"
            };
            return Err(format!(
                "concave tool tile {expected:?} is missing ({why}): inspector tab {}, concave \
                 mode {}, selected row {}, locked hint {:?}, inspector: [{}]",
                ed.get_inspector_tab(),
                ed.get_inspector_concave_mode(),
                ed.get_selected_tier_index(),
                self.ui.global::<GuideModel>().get_locked_hint(),
                self.inspector_dump()
            ));
        };
        self.click_and_invoke(&tile)?;
        pump(40);
        let picked = tile
            .handle
            .as_ref()
            .and_then(uiprobe::ElementHandle::accessible_checked);
        debug_check("Tool Shape selection", &Some(true), &picked);
        if picked != Some(true) {
            return Err(format!(
                "Tool Shape tile {expected:?} was clicked but reads as {picked:?}"
            ));
        }
        Ok(())
    }

    fn reveal_concave_controls(&mut self) -> Result<(), String> {
        let editor = self.ui.global::<EditorModel>();
        if editor.get_inspector_collapsed() {
            let header = targets::run_label(&self.view(), "INSPECTOR")
                .ok_or("Inspector header is missing")?;
            self.click_and_invoke(&header)?;
        }
        if editor.get_inspector_tab() != 0 {
            self.film_inspector_tab(0)?;
        }
        if editor.get_tier_table_collapsed() {
            let header = targets::run_label_start(&self.view(), "TIERS (")
                .ok_or("Tiers header is missing")?;
            self.click_and_invoke(&header)?;
        }
        pump(60);

        Ok(())
    }

    /// The plunge lesson clicks only the row, the Stroke segment and Save.
    pub(super) fn film_edit_concave_tier(
        &mut self,
        tier: &str,
        change: &ConcaveEntry,
    ) -> Result<(), String> {
        self.reveal_concave_controls()?;
        self.film_select_tier(tier)?;
        if let Some(tool) = change.tool {
            self.choose_concave_tool(tool.code())?;
        }
        for (label, text) in [
            ("Facet Name", &change.name),
            ("Angle in Degrees", &change.angle),
            ("Index Positions", &change.indices),
            (DIAMETER_FIELD, &change.diameter_ratio),
            ("Tool Angle, Included Angle in Degrees", &change.tool_angle),
        ] {
            if let Some(value) = text {
                self.type_concave_field(label, value)?;
            }
        }
        if let Some(motion) = change.motion {
            self.choose_stroke(motion == ToolMotion::Reciprocating)?;
        }
        self.commit_concave("Save Concave Tier")
    }

    /// Film a complete draft in a blank concave form.
    pub(super) fn film_add_concave_tier(&mut self, tier: &ConcaveTier) -> Result<(), String> {
        self.reveal_concave_controls()?;
        let btn = self.add_tier_menu_item("Concave Tier")?;
        self.click_and_invoke(&btn)?;
        pump(80);
        self.rec.hold(pacing::FIELD_PAUSE)?;

        // The whole form is mounted only once it has loaded after the click that chose it; a
        // form that never loads is reported by the first field lookup.
        pacing::wait_real(Duration::from_secs(3), || {
            self.inspector_label_state("Tool Shape") == Some(true)
        });
        for step in concave_steps(&concave_tier_form_fields(tier)) {
            match step {
                ConcaveStep::Field { label, text } => self.type_concave_field(label, &text)?,
                ConcaveStep::Tool(tool) => self.choose_concave_tool(&tool)?,
                ConcaveStep::Reciprocating => self.choose_stroke(true)?,
            }
        }
        self.commit_concave("Add Concave Tier")
    }

    fn type_concave_field(&mut self, label: &str, value: &str) -> Result<(), String> {
        let spot = self
            .input_spot(label)?
            .ok_or_else(|| format!("concave field {label:?} is missing"))?;
        self.click_and_type(&spot, value)
    }

    fn choose_stroke(&mut self, reciprocating: bool) -> Result<(), String> {
        let wanted = if reciprocating {
            "Back and Forth"
        } else {
            "One Way"
        };
        let motion = self
            .inspector_form_control(wanted, uiprobe::AccessibleRole::RadioButton)?
            .ok_or("the Stroke segment is missing")?;
        let checked = motion
            .handle
            .as_ref()
            .and_then(uiprobe::ElementHandle::accessible_checked)
            .ok_or("the Stroke segment has no checked-state readback")?;
        if !checked {
            self.click_and_invoke(&motion)?;
        }
        let motion_now = motion
            .handle
            .as_ref()
            .and_then(uiprobe::ElementHandle::accessible_checked);
        debug_check("Stroke segment checked", &Some(true), &motion_now);
        if motion_now != Some(true) {
            return Err("the Stroke click did not set the requested motion".into());
        }

        Ok(())
    }

    fn commit_concave(&mut self, commit_label: &str) -> Result<(), String> {
        let commit = self
            .inspector_form_control(commit_label, uiprobe::AccessibleRole::Button)?
            .ok_or_else(|| format!("concave form commit button {commit_label:?} is missing"))?;

        self.click_and_invoke(&commit)?;
        pump(80);
        // The picture after the step shows the true end of the form (its last line and the spacer
        // above the pinned button), not wherever the last field lookup left it. Cosmetic, so a
        // form that cannot scroll any more is not an error.
        if let Err(reason) = self.scroll_inspector(-3000.0) {
            debug_log::route(&format!(
                "no scroll to the end of the concave form: {reason}"
            ));
        }
        Ok(())
    }
}
