//! Visible widget routes for `Perform` recipes; the harness never silently commits a step.

use crate::{
    debug_log::{self, debug_check, debug_check_with},
    director::{Film, snap},
    pacing,
    settle_rules::{
        LastTouch, SettleMark, blank_tier_form, entry_left, girdle_preset_form, last_touch,
        omitted_field_changed, supplied_tier_mismatch,
    },
    support::app::pump,
    targets,
};
use pleochroma_cut::{
    EditorModel, GuideModel, PathsModel, SolidPreviewModel, TuneModel, VariantsModel,
    harness_lessons::film_command::FilmCommand, harness_support,
};
use pleochroma_editor::{
    guide::{HistoryView, OptimizeView, Perform, TierEntry},
    view_model::row_format::{TierForm, tier_form_fields},
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

mod concave;
mod new_design;
mod row_helpers;

impl Film<'_> {
    /// Runs `perform` through visible widgets, waits for step `n`, and advances.
    pub(crate) fn perform_step(
        &mut self,
        n: usize,
        perform: Option<&Perform>,
        label: &str,
    ) -> Result<(), String> {
        self.perform_n = n;
        let before = self.settlement_start();
        let previous_mode = self.ui.global::<SolidPreviewModel>().get_view_mode();
        if let Some(recipe) = perform {
            self.drive_perform(recipe)?;
        } else {
            return Err(format!(
                "{label}: no authored filmed action; GuideModel.go_on is forbidden"
            ));
        }
        self.wait_after_perform(n, label, before, previous_mode)
    }

    fn wait_after_perform(
        &mut self,
        n: usize,
        label: &str,
        before: SettleMark,
        previous_mode: i32,
    ) -> Result<(), String> {
        let ui = self.ui;
        pump(40);
        let mut question = false;
        let met = self.rec.wait_while_recording(pacing::STEP_TIMEOUT, || {
            let s = snap(ui);
            if !s.at(n) || s.done {
                return true;
            }
            if ui.global::<EditorModel>().get_unsaved_dialog_open() {
                question = true;
                return true;
            }
            false
        })?;
        if question {
            return Err(format!("{label}: the unsaved-changes question appeared"));
        }
        let end = snap(ui);
        if !met || (end.at(n) && !end.done) {
            let err = ui.global::<EditorModel>().get_tier_form_error();
            let tiers = ui.global::<EditorModel>().get_tiers();
            let count = tiers.row_count();
            let first = tiers.row_data(0).map(|r| {
                format!(
                    "name={:?},angle={:?},idx={:?},kind={},ctext={:?}",
                    r.name.as_str(),
                    r.angle_full.as_str(),
                    r.indices_full.as_str(),
                    r.constraint_kind,
                    r.constraint_text.as_str()
                )
            });
            return Err(format!(
                "{label}: the goal was not met in time (tiers={count}, row0={first:?}, form_err={err:?}, waiting={:?})",
                ui.global::<GuideModel>().get_current().waiting
            ));
        }
        let hold = if self.settle_performed_trace(before, previous_mode)
            .map_err(|why| format!("{label}: {why}"))?
        {
            pacing::RENDER_HOLD
        } else {
            pacing::RESULT_HOLD
        };
        if snap(ui).at(n) {
            self.rec.hold(hold)?;
        }
        self.advance_step(n)
    }

    /// Dispatches one `Perform` variant to its filmed widget route.
    fn drive_perform(&mut self, perform: &Perform) -> Result<(), String> {
        debug_log::route_perform(perform);
        match perform {
            Perform::NewDesign {
                template_index,
                spec,
            } => self.film_new_design(*template_index, spec),
            Perform::Tier(entry) => self.film_tier(entry),
            Perform::TierAction(action) => {
                if let Some(problem) = perform.problem() {
                    return Err(problem);
                }
                self.film_tier_action(action)
            }
            Perform::AddConcaveTier(tier) => self.film_add_concave_tier(tier),
            Perform::EditConcaveTier { tier, change } => self.film_edit_concave_tier(tier, change),
            Perform::SelectTier(name) => self.film_select_tier(name).map(|_| ()),
            Perform::Steps(series) => self.film_steps(series),
            Perform::MirrorTier { tier, suffix } => self.film_mirror_tier(tier, suffix),
            Perform::ClearRelation(tier) => self.film_clear_relation(tier),
            Perform::TierNote { tier, text } => self.film_tier_note(tier, text),
            Perform::CheaterOffset { tier, text } => self.film_cheater_offset(tier, text),
            Perform::GearIndexOffset(text) => self.film_gear_index_offset(text),
            Perform::PickMeetCorner(tier) => self.film_pick_meet_corner(tier),
            Perform::Material(name) => self.film_material(name),
            Perform::Yield { girdle_diameter_mm } => self.film_yield(*girdle_diameter_mm),
            Perform::ViewMode(mode) => self.film_view_mode(*mode),
            Perform::InspectorTab(tab) => self.film_inspector_tab(tab.index()),
            Perform::OptimizeView(view) => self.film_optimize_view(*view),
            Perform::HistoryView(view) => self.film_history_view(*view),
            // The Auto-Solve lesson's step says not to press Solve: the video waits for the solve
            // the edit armed.
            Perform::Command(id)
                if id.as_str() == pleochroma_editor::guide::CMD_SOLVE
                    && self.id == "solving-auto-solve" =>
            {
                self.wait_for_auto_solve()
            }
            Perform::Command(id) => {
                let command = FilmCommand::by_id(id)
                    .ok_or_else(|| format!("no filmed command for {id:?}"))?;
                self.film_command(command)
            }
            Perform::Sequence(parts) => {
                for part in parts {
                    self.drive_perform(part)?;
                    pump(30);
                }
                Ok(())
            }
        }
    }

    /// The Optimize tab with `view` picked through its Search, Tune or Paths segment.
    fn film_optimize_view(&mut self, view: OptimizeView) -> Result<(), String> {
        if self.ui.global::<EditorModel>().get_inspector_tab() != 2 {
            self.film_inspector_tab(2)?;
        }
        let label = match view {
            OptimizeView::Search => "Search",
            OptimizeView::Tune => "Tune",
            OptimizeView::Paths => "Paths",
        };
        self.press_label(label)?;
        let ui = self.ui;
        let picked = pacing::wait_real(pacing::STEP_TIMEOUT, || match view {
            OptimizeView::Search => {
                !ui.global::<TuneModel>().get_active() && !ui.global::<PathsModel>().get_active()
            }
            OptimizeView::Tune => {
                ui.global::<TuneModel>().get_active() && !ui.global::<PathsModel>().get_active()
            }
            OptimizeView::Paths => ui.global::<PathsModel>().get_active(),
        });
        if !picked {
            return Err(format!(
                "the {label} segment did not pick the {view:?} view"
            ));
        }
        Ok(())
    }

    /// The History tab with `view` picked through its Steps, Trials or Variants segment.
    fn film_history_view(&mut self, view: HistoryView) -> Result<(), String> {
        if self.ui.global::<EditorModel>().get_inspector_tab() != 4 {
            self.film_inspector_tab(4)?;
        }
        let (label, index) = match view {
            HistoryView::Steps => ("Steps", 0),
            HistoryView::Trials => ("Trials", 2),
            HistoryView::Variants => ("Variants", 1),
        };
        self.press_label(label)?;
        let ui = self.ui;
        let picked = pacing::wait_real(pacing::STEP_TIMEOUT, || {
            ui.global::<VariantsModel>().get_view() == index
        });
        if !picked {
            return Err(format!(
                "the {label} segment did not pick the {view:?} view"
            ));
        }
        Ok(())
    }

    /// Waits for the solve the last edit armed to run by itself and finish the step, shown as a
    /// time-lapse. Nothing is pressed: a solve that does not come fails the lesson.
    fn wait_for_auto_solve(&mut self) -> Result<(), String> {
        debug_log::route("auto-solve: waiting for the solve to start by itself, no Solve press");
        let ui = self.ui;
        let n = self.perform_n;
        let solved = self.rec.wait_while_recording(Duration::from_secs(10), || {
            let s = snap(ui);
            !s.at(n) || s.done
        })?;
        if solved {
            return Ok(());
        }
        let budget = ui.global::<EditorModel>().get_auto_solve_budget_ms();
        Err(format!(
            "auto-solve did not solve the edit by itself within 10 s, and the step says not to press Solve \
             (Auto-Solve time {budget} ms)"
        ))
    }

    /// Films adding or editing a flat tier through the Tier inspector.
    pub(crate) fn film_tier(&mut self, entry: &TierEntry) -> Result<(), String> {
        self.film_tier_from(entry, false)
    }

    /// Adds a girdle the way the lesson names: + Add Tier, the preset button, the name, the
    /// indices, Add.
    pub(crate) fn film_girdle_by_preset(&mut self, entry: &TierEntry) -> Result<(), String> {
        self.film_tier_from(entry, true)
    }

    /// Presses the Girdle Facet Preset of the blank Tier form. The Angle field is not read back:
    /// it can be scrolled out of the form, and the check after Add compares the whole entry.
    fn press_girdle_preset(&mut self) -> Result<(), String> {
        let preset = self
            .inspector_form_control(
                "Girdle Facet Preset (90\u{b0}, Scale = 1)",
                uiprobe::AccessibleRole::Button,
            )?
            .ok_or("the Girdle Facet Preset button is missing")?;
        self.click_and_invoke(&preset)?;
        pump(40);
        self.rec.hold(pacing::FIELD_PAUSE)
    }

    /// Films the Tier form for `entry`, typing only what the form does not show yet; `preset`
    /// fills the blank form with the Girdle Facet Preset first.
    fn film_tier_from(&mut self, entry: &TierEntry, preset: bool) -> Result<(), String> {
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
        // Wheel back up only when the tier table's toolbar is out of view (a tall tab scrolled the
        // editor dock). Otherwise the form stays where it stands: each field is brought into view
        // when it is typed into, so the cursor visits the scroll bar only when a field needs it.
        let toolbar_shown = targets::role_label(
            &self.view(),
            "+ Add Tier",
            uiprobe::AccessibleRole::Button,
            Some("TierTableToolbar"),
        )
        .is_some();
        if !toolbar_shown {
            self.scroll_inspector(3000.0)?;
        }

        let mut edit_pos: Option<i32> = None;
        if let Some(target_name) = &entry.edit {
            let pos = self.film_select_tier(target_name)?;
            edit_pos = Some(pos);
            if let Some(discard_btn) = targets::run_label_start(&self.view(), "Discard Draft") {
                self.click_and_invoke(&discard_btn)?;
                pump(40);
            }
        } else {
            let add = targets::role_label(
                &self.view(),
                "+ Add Tier",
                uiprobe::AccessibleRole::Button,
                Some("TierTableToolbar"),
            )
            .ok_or_else(|| "+ Add Tier is not visible".to_owned())?;
            self.click_and_invoke(&add)?;
            let fresh = editor.get_selected_tier_index();
            debug_check("selected tier index after + Add Tier", &-1, &fresh);
            if fresh != -1 {
                return Err("+ Add Tier did not open a fresh form".into());
            }
            pump(80);
            self.rec.hold(pacing::FIELD_PAUSE)?;
        }

        // Counted and read before the first key: a field applies as soon as it is left.
        let tiers_before = editor.get_tiers().row_count();
        // What the form shows before anything is typed: the preset, the picked row, or blank.
        let shown = if preset {
            self.press_girdle_preset()?;
            girdle_preset_form()
        } else if let (Some(at), Some(tier)) = (edit_pos, entry.edit.as_deref()) {
            let design = harness_support::editor_design()
                .ok_or_else(|| format!("{tier}: the editor has no live design"))?;
            usize::try_from(at)
                .ok()
                .and_then(|row| tier_form_fields(&design, row))
                .ok_or_else(|| format!("{tier}: row {at} holds no flat tier"))?
        } else {
            blank_tier_form()
        };
        let left = entry_left(entry, &shown);
        self.fill_tier_fields(&left)?;
        self.commit_and_check_tier(entry, edit_pos, &shown, tiers_before, last_touch(&left))
    }

    /// Types the fields `entry` supplies into the open Tier form.
    fn fill_tier_fields(&mut self, entry: &TierEntry) -> Result<(), String> {
        if let Some(angle) = &entry.angle {
            let spot = self
                .input_spot("Angle in Degrees")?
                .ok_or_else(|| "required Angle in Degrees field is missing".to_owned())?;
            self.click_and_type(&spot, angle)?;
        }

        if let Some((kind, text)) = &entry.meets {
            self.film_tier_meets(*kind, text)?;
        }

        if let Some(name) = &entry.name {
            let spot = self
                .input_spot("Facet Name")?
                .ok_or("Facet Name input is missing")?;
            self.click_and_type(&spot, name)?;
        }

        if let Some(indices) = &entry.indices {
            let spot = self
                .input_spot("Index Positions")?
                .ok_or_else(|| "required Index Positions field is missing".to_owned())?;
            self.click_and_type(&spot, indices)?;
        }
        Ok(())
    }

    /// Commits the Tier form and checks the tier count, the committed tier of the design and that
    /// no field the entry omits changed. `edit_pos` is the edited tier row, `None` for an added
    /// tier; `before` and `tiers_before` are what stood before the first key.
    fn commit_and_check_tier(
        &mut self,
        entry: &TierEntry,
        edit_pos: Option<i32>,
        before: &TierForm,
        tiers_before: usize,
        last: LastTouch,
    ) -> Result<(), String> {
        let editor = self.ui.global::<EditorModel>();
        let label = if edit_pos.is_some() {
            "Edit Tier"
        } else {
            "Add Tier"
        };
        let wanted_edit_index = edit_pos.unwrap_or(-1);
        let edited = editor.get_selected_tier_index();
        debug_check(
            "edited tier index before commit",
            &wanted_edit_index,
            &edited,
        );
        if edited != wanted_edit_index {
            return Err(format!(
                "{label}: wrong form selection before commit: expected edited_index={wanted_edit_index}, actual={}, before_count={tiers_before}",
                editor.get_selected_tier_index()
            ));
        }
        row_helpers::commit_tier_form(self, label, edit_pos.is_none(), tiers_before, last)?;
        let wanted_count = tiers_before + usize::from(edit_pos.is_none());
        let counted = editor.get_tiers().row_count();
        debug_check("tier count after the commit", &wanted_count, &counted);
        if counted != wanted_count {
            return Err(format!(
                "{label}: unexpected tier count: before={tiers_before}, after={}, edit_index={:?}, form_error={:?}, guide_waiting={:?}",
                editor.get_tiers().row_count(),
                editor.get_selected_tier_index(),
                editor.get_tier_form_error(),
                self.ui.global::<GuideModel>().get_current().waiting
            ));
        }
        // The committed tier is the edited row, or for an add the last flat tier of the design.
        let design = harness_support::editor_design()
            .ok_or_else(|| format!("{label}: the editor has no live design"))?;
        let row = edit_pos
            .map_or_else(
                || design.tiers.len().checked_sub(1),
                |at| usize::try_from(at).ok(),
            )
            .ok_or_else(|| format!("{label}: the committed tier has no row"))?;
        let mut mismatch = None;
        pacing::wait_real(Duration::from_millis(1200), || {
            mismatch = harness_support::editor_design().map_or_else(
                || Some("the editor has no live design".to_owned()),
                |design| supplied_tier_mismatch(entry, &design, row),
            );
            mismatch.is_none()
        });
        if let Some(why) = mismatch {
            return Err(self.cfg.safe_text(
                &format!("{label}: a supplied field did not commit: {why}"),
                "the committed tier",
            ));
        }
        if edit_pos.is_some() {
            let after = harness_support::editor_design()
                .and_then(|design| tier_form_fields(&design, row))
                .ok_or_else(|| format!("{label}: edited row {row} disappeared"))?;
            if let Some(why) = omitted_field_changed(entry, before, &after) {
                return Err(self
                    .cfg
                    .safe_text(&format!("{label}: {why}"), "the committed tier"));
            }
        }
        if !editor.get_tier_form_error().is_empty() {
            return Err(format!("{label}: {}", editor.get_tier_form_error()));
        }
        Ok(())
    }

    /// Films choosing the Meets kind `kind` in the Tier form and typing its value `text`.
    fn film_tier_meets(&mut self, kind: i32, text: &str) -> Result<(), String> {
        let (millimeter_label, percent_label) = match kind {
            0 => ("Unspecified Vertex", None),
            1 => ("Named Facet(s)", None),
            2 => ("Exact Scale Value", None),
            3 => ("Cut to Depth (mm)", None),
            4 => ("Girdle Thickness (mm)", Some("Girdle Thickness (%)")),
            5 => ("Table Width (mm)", Some("Table Width (%)")),
            6 => ("Center Point", None),
            _ => return Err(format!("unknown Meets option {kind}")),
        };
        let radio = uiprobe::AccessibleRole::RadioButton;
        let mut label = millimeter_label;
        let segment = if let Some(control) = self.inspector_form_control(label, radio)? {
            control
        } else {
            label =
                percent_label.ok_or_else(|| format!("Meets segment {label:?} is not visible"))?;
            self.inspector_form_control(label, radio)?
                .ok_or_else(|| format!("Meets segment {label:?} is not visible"))?
        };
        self.click_and_invoke(&segment)?;
        if percent_label.is_some() && !text.is_empty() {
            let unit = self
                .inspector_form_control("Millimeters", radio)?
                .ok_or("the Millimeters unit is not visible")?;
            if unit
                .handle
                .as_ref()
                .and_then(uiprobe::ElementHandle::accessible_checked)
                != Some(true)
            {
                self.click_and_invoke(&unit)?;
                let checked = self
                    .inspector_form_control("Millimeters", radio)?
                    .and_then(|spot| spot.handle)
                    .and_then(|handle| handle.accessible_checked());
                if checked != Some(true) {
                    return Err("the Millimeters unit was not selected".into());
                }
            }
            label = millimeter_label;
        }
        let picked = self
            .inspector_form_control(label, radio)?
            .and_then(|spot| spot.handle)
            .and_then(|handle| handle.accessible_checked());
        debug_check_with("Meets selection", &true, &picked, picked == Some(true));
        if picked != Some(true) {
            return Err(format!(
                "Meets segment {label:?} does not read as picked ({picked:?})"
            ));
        }
        self.rec.hold(pacing::FIELD_PAUSE)?;

        if kind != 0 && !text.is_empty() {
            let value_label = match kind {
                1 => "Facet Names This Facet Meets",
                2 => "Exact Scale Value",
                3..=5 => "Value in Millimeters",
                _ => return Err(format!("unsupported Meets value kind {kind}")),
            };
            let spot = self
                .input_spot(value_label)?
                .ok_or_else(|| format!("Meets kind {kind}: {value_label} field is missing"))?;
            self.click_and_type(&spot, text)?;
            let after = self
                .inspector_form_control(label, radio)?
                .and_then(|spot| spot.handle)
                .and_then(|handle| handle.accessible_checked());
            if after != Some(true) {
                return Err(format!(
                    "Meets selection changed while typing {value_label}: {label:?} reads {after:?}"
                ));
            }
        }
        Ok(())
    }

    /// Reveals a tier row's name and angle with filmed scrolling, without selecting the row.
    pub(crate) fn film_reveal_tier(&mut self, name: &str) -> Result<(), String> {
        row_helpers::reveal_tier_row(self, name).map(|_| ())
    }

    /// Films selecting a tier row by its fully visible name text center.
    pub(crate) fn film_select_tier(&mut self, name: &str) -> Result<i32, String> {
        row_helpers::click_tier_row(self, name)
    }
}
