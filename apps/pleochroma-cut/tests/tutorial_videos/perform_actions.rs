//! Secondary filmed widget routes for `Perform` recipes: steps ladder, mirroring, tier notes,
//! material selection, yield, solid view modes and inspector tabs. The toolbar commands are in
//! `command_bar`.

use crate::{
    debug_log::{debug_check, debug_check_with},
    director::Film,
    pacing,
    settle_rules::setting_mismatch,
    support::app::pump,
    targets::{self, Query, Spot},
};
use pleochroma_cut::{
    EditorModel, GuideModel, KeyboardHolder, SolidPreviewModel, harness_kit::said,
    harness_routes::stone, harness_support,
};
use pleochroma_cut_core::Design;
use pleochroma_editor::guide::StepSeries;
use slint::{ComponentHandle, Model};
use std::time::Duration;

mod command_bar;
mod command_routes;

/// Mock time held before the Solve button is clicked: the app's auto-solve debounce and a little
/// more, so an auto-solve armed by the edit before it has started (and can be waited for) before
/// the click sets off.
pub const AUTO_SOLVE_SETTLE: Duration =
    pleochroma_editor::solve_policy::AUTO_SOLVE_DEBOUNCE.saturating_add(Duration::from_millis(50));

/// The component that holds the Steps / Mirror panel. The Tier form in the inspector carries
/// fields with the same labels ("Index Positions"), so every lookup is scoped to it.
const TOOLBAR_COMPONENT: &str = "TierTableToolbar";

/// Whether a typed value and its readback say the same: equal as numbers when both are numbers
/// (the app shows "0.50" for a typed "0.5"), else equal as trimmed text.
fn same_value(actual: &str, expected: &str) -> bool {
    match (actual.trim().parse::<f64>(), expected.trim().parse::<f64>()) {
        (Ok(a), Ok(b)) => (a - b).abs() <= 1.0e-9,
        _ => actual.trim() == expected.trim(),
    }
}

/// Waits up to two seconds until what `held` reads from the design for tier `row` says `text`,
/// and returns what is held at the end, "" for nothing.
fn wait_stored(row: i32, text: &str, held: fn(&Design, usize) -> Option<String>) -> String {
    let mut stored = String::new();
    pacing::wait_real(Duration::from_secs(2), || {
        stored = harness_support::editor_design()
            .zip(usize::try_from(row).ok())
            .and_then(|(design, row)| held(&design, row))
            .unwrap_or_default();
        same_value(&stored, text)
    });
    stored
}

impl Film<'_> {
    /// The toolbar is above the row `ScrollView`, not inside it. Its clipping
    /// boundary is the whole editor dock (which scrolls on a short window).
    fn toolbar_viewport(&self) -> Option<Spot> {
        let view = self.view();
        let toolbar = view
            .root
            .query_descendants()
            .match_inherits(TOOLBAR_COMPONENT)
            .find_first()?;
        let dock = targets::run(&view, &Query::Id("EditorView::dock_scroll"))?;
        Spot::of(&toolbar).clipped_to(&dock, view.size)
    }

    /// The visible text input labelled `label` inside the Steps / Mirror toolbar panel.
    fn toolbar_input(&self, label: &str) -> Option<Spot> {
        let view = self.view();
        let toolbar = view
            .root
            .query_descendants()
            .match_inherits(TOOLBAR_COMPONENT)
            .find_first()?;
        let viewport = self.toolbar_viewport()?;
        toolbar
            .query_descendants()
            .match_accessible_role(uiprobe::AccessibleRole::TextInput)
            .find_all()
            .into_iter()
            .filter(|element| element.accessible_label().is_some_and(|name| name == label))
            .map(|element| Spot::of(&element))
            .find_map(|spot| spot.clipped_to(&viewport, view.size))
    }

    /// The visible element labelled exactly `label` inside the Steps / Mirror toolbar panel.
    fn toolbar_label(&self, label: &str) -> Option<Spot> {
        let view = self.view();
        let viewport = self.toolbar_viewport()?;
        targets::role_label(
            &view,
            label,
            uiprobe::AccessibleRole::Button,
            Some(TOOLBAR_COMPONENT),
        )
        .and_then(|spot| spot.clipped_to(&viewport, view.size))
    }

    /// What every text input of the Steps / Mirror panel reads right now, for failure messages.
    fn toolbar_values(&self) -> String {
        let view = self.view();
        let Some(toolbar) = view
            .root
            .query_descendants()
            .match_inherits(TOOLBAR_COMPONENT)
            .find_first()
        else {
            return "no tier table toolbar".to_owned();
        };
        let fields: Vec<String> = toolbar
            .query_descendants()
            .match_accessible_role(uiprobe::AccessibleRole::TextInput)
            .find_all()
            .into_iter()
            .map(|element| {
                format!(
                    "{:?}={:?}",
                    element.accessible_label(),
                    element.accessible_value()
                )
            })
            .collect();
        self.cfg
            .safe_text(&fields.join(", "), "the Steps / Mirror panel")
    }

    /// Clicks the Steps / Mirror field `label` once and types `text` into it, then reads the
    /// field again from a fresh lookup (the handle found before the click can go stale if the
    /// panel is rebuilt) and requires it to hold `text`. A failure names the click, the holder of
    /// the keyboard, the value read and what every field of the panel reads.
    fn type_toolbar_field(&mut self, label: &str, text: &str) -> Result<(), String> {
        self.click_aimed(&format!("the Steps / Mirror field {label:?}"), |film| {
            film.toolbar_input(label).map(|spot| spot.center())
        })?;
        let ui = self.ui;
        let window = ui.window();
        let focused = pacing::wait_real(Duration::from_secs(1), || {
            harness_support::keyboard_holder(window) == KeyboardHolder::Line
        });
        let mut read = None;
        if focused {
            self.rec
                .press_keys(window, "Ctrl+A")
                .map_err(|e| format!("Steps / Mirror {label:?} select all: {e:?}"))?;
            self.rec
                .press_keys(window, "Backspace")
                .map_err(|e| format!("Steps / Mirror {label:?} clear: {e:?}"))?;
            pump(20);
            self.rec
                .type_text(window, text, pacing::KEY_HOLD)
                .map_err(|e| format!("Steps / Mirror {label:?} typing: {e:?}"))?;
            pacing::wait_real(Duration::from_millis(400), || {
                read = self
                    .toolbar_input(label)
                    .and_then(|spot| spot.handle)
                    .and_then(|handle| handle.accessible_value())
                    .map(|value| value.to_string());
                read.as_deref() == Some(text)
            });
            debug_check("toolbar field value", &Some(text), &read.as_deref());
            if read.as_deref() == Some(text) {
                return self.rec.hold(pacing::FIELD_PAUSE);
            }
        }
        let (cx, cy) = self.cursor;
        let holder = harness_support::keyboard_holder(window);
        Err(self.cfg.safe_text(
            &format!(
                "Steps / Mirror: typed field {label:?} readback mismatch: expected {text:?}; \
                 click at ({cx:.0}, {cy:.0}), keyboard holder {holder:?}, field read {read:?}, \
                 panel reads [{}]",
                self.toolbar_values()
            ),
            "the Steps / Mirror field readback",
        ))
    }

    /// Types `text` into the Steps / Mirror field `label` unless the field reads it already.
    fn fill_toolbar_field(&mut self, label: &str, text: &str) -> Result<(), String> {
        let shown = self
            .toolbar_input(label)
            .and_then(|spot| spot.handle)
            .and_then(|handle| handle.accessible_value());
        if shown.is_some_and(|value| crate::settle_rules::reads_already(&value, text)) {
            return Ok(());
        }
        self.type_toolbar_field(label, text)
    }

    /// Makes the Keep Linked tick box of the Steps / Mirror panel read `linked`, clicking it only
    /// when it reads the other way.
    fn set_keep_linked(&mut self, linked: bool) -> Result<(), String> {
        let checkbox = self
            .view()
            .root
            .query_descendants()
            .match_inherits(TOOLBAR_COMPONENT)
            .find_first()
            .ok_or("Steps / Mirror: the tier table toolbar is missing")?
            .query_descendants()
            .match_accessible_role(uiprobe::AccessibleRole::Checkbox)
            .find_all()
            .into_iter()
            .find(|element| {
                element
                    .accessible_label()
                    .is_some_and(|name| name == "Keep Linked")
            })
            .ok_or_else(|| "Steps / Mirror: Keep Linked checkbox is missing".to_owned())?;
        let checked = checkbox
            .accessible_checked()
            .ok_or_else(|| "Keep Linked has no checked-state readback".to_owned())?;
        let viewport = self
            .toolbar_viewport()
            .ok_or("Steps / Mirror toolbar viewport is missing")?;
        let checkbox_spot = Spot::of(&checkbox)
            .clipped_to(&viewport, self.view().size)
            .ok_or("Keep Linked checkbox is clipped outside the toolbar")?;
        if checked != linked {
            self.click_and_invoke(&checkbox_spot)?;
        }
        debug_check(
            "Keep Linked checked",
            &Some(linked),
            &checkbox.accessible_checked(),
        );
        if checkbox.accessible_checked() != Some(linked) {
            return Err(format!(
                "Keep Linked readback: wanted {linked}, got {:?}",
                checkbox.accessible_checked()
            ));
        }
        Ok(())
    }

    /// Films the Steps / Mirror panel: opens it, fills each series field and clicks Generate.
    pub(crate) fn film_steps(&mut self, series: &StepSeries) -> Result<(), String> {
        if self.ui.global::<EditorModel>().get_tier_table_collapsed() {
            let header = targets::run_label_start(&self.view(), "TIERS (")
                .ok_or("Tiers header is missing")?;
            self.click_and_invoke(&header)?;
        }
        pump(50);
        if self.toolbar_input("Ladder Name").is_none() {
            let toggle = targets::role_label(
                &self.view(),
                "Steps / Mirror",
                uiprobe::AccessibleRole::Button,
                Some(TOOLBAR_COMPONENT),
            )
            .ok_or("Steps / Mirror panel toggle is missing")?;
            self.click_and_invoke(&toggle)?;
            self.hold(pacing::FIELD_PAUSE)?;
        }
        let count_str = series.count.to_string();
        for (label, val) in [
            ("Ladder Name", series.name.as_str()),
            ("Start Angle in Degrees", series.start.as_str()),
            ("Step in Degrees", series.step.as_str()),
            ("Number of Tiers", count_str.as_str()),
            ("Index Positions", series.indices.as_str()),
            ("Anchor Scale Value", series.anchor.as_str()),
        ] {
            self.fill_toolbar_field(label, val)?;
        }
        self.set_keep_linked(series.linked)?;
        let editor = self.ui.global::<EditorModel>();
        let before = editor.get_tiers().row_count();
        let generate = self
            .toolbar_label("Generate")
            .ok_or_else(|| "Steps / Mirror: Generate is missing in the toolbar".to_owned())?;
        self.click_and_invoke(&generate)?;
        pump(80);
        let tiers = editor.get_tiers();
        if tiers.row_count()
            != before + usize::try_from(series.count).map_err(|_| "invalid series count")?
        {
            return Err("Generate did not add exactly the requested tiers".into());
        }
        let start = series
            .start
            .parse::<f64>()
            .map_err(|_| "series start is not numeric")?;
        let increment = series
            .step
            .parse::<f64>()
            .map_err(|_| "series increment is not numeric")?;
        for rung in 0..series.count {
            let name = format!("{}{}", series.name, rung + 1);
            let rows: Vec<_> = tiers
                .iter()
                .filter(|row| row.name.as_str() == name)
                .collect();
            if rows.len() != 1 {
                return Err(format!(
                    "Generate: expected unique {name:?}, got {} rows",
                    rows.len()
                ));
            }
            let row = &rows[0];
            let angle = row
                .angle_full
                .parse::<f64>()
                .map_err(|_| format!("{name}: invalid angle"))?;
            let expected = f64::from(rung).mul_add(increment, start);
            if (angle - expected).abs() > 1e-8
                || (rung == 0 && !row.relation_text.is_empty())
                || (rung > 0 && series.linked == row.relation_text.is_empty())
            {
                return Err(format!(
                    "{name}: angle={}, expected={expected}, relation={:?}, Keep Linked={}",
                    row.angle_full, row.relation_text, series.linked
                ));
            }
        }
        // The model readback above proves the generated values; reveal each row in the
        // table so the recording also shows its visible name and angle, even when the
        // ladder is longer than the viewport.
        for rung in 0..series.count {
            let name = format!("{}{}", series.name, rung + 1);
            self.film_reveal_tier(&name)?;
            self.hold(Duration::from_millis(1500))?;
        }
        Ok(())
    }

    /// Films mirroring a tier to the other block via the Steps / Mirror toolbar panel.
    pub(crate) fn film_mirror_tier(&mut self, tier: &str, suffix: &str) -> Result<(), String> {
        self.film_select_tier(tier)?;
        if self
            .toolbar_input("Name Suffix for the Mirrored Tier")
            .is_none()
        {
            let toggle = targets::role_label(
                &self.view(),
                "Steps / Mirror",
                uiprobe::AccessibleRole::Button,
                Some(TOOLBAR_COMPONENT),
            )
            .ok_or("Steps / Mirror panel toggle is missing")?;
            self.click_and_invoke(&toggle)?;
            self.hold(pacing::FIELD_PAUSE)?;
        }
        self.fill_toolbar_field("Name Suffix for the Mirrored Tier", suffix)?;
        let btn = self
            .toolbar_label("Mirror")
            .ok_or("Mirror button is missing in the toolbar")?;
        self.click_and_invoke(&btn)?;
        pump(80);
        Ok(())
    }

    /// Films clicking "Remove Relation" on a tier.
    pub(crate) fn film_clear_relation(&mut self, tier: &str) -> Result<(), String> {
        let row = self.film_select_tier(tier)?;
        let remove = self
            .inspector_form_control("Remove Relation", uiprobe::AccessibleRole::Button)?
            .ok_or("Remove Relation button is missing")?;
        self.click_and_invoke(&remove)?;
        pump(80);
        if self
            .ui
            .global::<EditorModel>()
            .get_tiers()
            .row_data(usize::try_from(row).map_err(|_| format!("{tier}: no row index"))?)
            .is_none_or(|row| !row.relation_text.is_empty())
        {
            return Err(format!("{tier}: Remove Relation did not free the tier"));
        }
        Ok(())
    }

    /// Films setting the note of `tier` with Enter in its field, or clearing it with Clear Note.
    pub(crate) fn film_tier_note(&mut self, tier: &str, text: &str) -> Result<(), String> {
        let row = self.film_select_tier(tier)?;
        if text.is_empty() {
            let clear = self
                .inspector_form_control("Clear Note", uiprobe::AccessibleRole::Button)?
                .ok_or("Clear Note button is missing")?;
            self.click_and_invoke(&clear)?;
        } else {
            let spot = self
                .input_spot("Note for This Tier")?
                .ok_or("tier note input is missing")?;
            self.click_and_type(&spot, text)?;
            // There is no Set Note button: the field applies on Enter or when it is left.
            self.rec
                .press_keys(self.ui.window(), "Return")
                .map_err(|e| format!("Note Return: {e:?}"))?;
        }
        pump(80);
        let stored = wait_stored(row, text, |design, row| {
            design.tier_note(row).map(str::to_owned)
        });
        self.verify_tier_annotation("Note for This Tier", text, &stored)?;
        self.hold(pacing::RESULT_HOLD)?;
        Ok(())
    }

    /// Films setting the cheater offset of `tier` with Enter in its field, or clearing it with
    /// Clear Cheater Offset.
    pub(crate) fn film_cheater_offset(&mut self, tier: &str, text: &str) -> Result<(), String> {
        let row = self.film_select_tier(tier)?;
        if text.is_empty() {
            let clear = self
                .inspector_form_control("Clear Cheater Offset", uiprobe::AccessibleRole::Button)?
                .ok_or("Clear Cheater Offset button is missing")?;
            self.click_and_invoke(&clear)?;
        } else {
            let spot = self
                .input_spot("Cheater Offset in Degrees")?
                .ok_or("cheater offset input is missing")?;
            self.click_and_type(&spot, text)?;
            // There is no Set Cheater Offset button: the field applies on Enter or when left.
            self.rec
                .press_keys(self.ui.window(), "Return")
                .map_err(|e| format!("Cheater offset Return: {e:?}"))?;
        }
        pump(80);
        let stored = wait_stored(row, text, |design, row| {
            design
                .cheater_offset_deg(row)
                .map(|degrees| degrees.to_string())
        });
        self.verify_tier_annotation("Cheater Offset in Degrees", text, &stored)?;
        self.hold(pacing::RESULT_HOLD)?;
        Ok(())
    }

    /// Films setting or clearing the Design Settings sheet's Index offset field with its visible
    /// input: opens the sheet from the Edit button, types the teeth and presses Enter.
    pub(crate) fn film_gear_index_offset(&mut self, text: &str) -> Result<(), String> {
        self.ensure_design_place()?;
        self.film_inspector_tab(0)?;
        let edit = targets::run_label(&self.view(), "Edit Design Settings")
            .ok_or("the Design Settings Edit button is missing")?;
        self.click_and_invoke(&edit)?;
        self.hold(pacing::MENU_HOLD)?;
        let field = targets::run_label(&self.view(), "Index offset (teeth)")
            .ok_or("the Index offset field is missing")?;
        self.click_and_type(&field, text)?;
        self.rec
            .press_keys(self.ui.window(), "Return")
            .map_err(|e| format!("Index offset Return: {e:?}"))?;
        pump(80);
        // Before the sheet closes, so that a failure picture shows the field.
        self.require_setting("Index offset (teeth)", text, |design| {
            Some(design.meta.gear_index_offset)
        })?;
        self.rec
            .press_keys(self.ui.window(), "Escape")
            .map_err(|e| format!("close Design Settings: {e:?}"))?;
        self.hold(pacing::RESULT_HOLD)?;
        Ok(())
    }

    /// Requires the design to hold the number typed into the field `label`, which `held` reads.
    fn require_setting(
        &self,
        label: &str,
        typed: &str,
        held: fn(&Design) -> Option<f64>,
    ) -> Result<(), String> {
        let mut why = None;
        pacing::wait_real(Duration::from_secs(2), || {
            let value = harness_support::editor_design().as_ref().and_then(held);
            why = setting_mismatch(label, typed, value);
            why.is_none()
        });
        let Some(mut why) = why else {
            return Ok(());
        };
        if let Some(toast) = said::toast(self.ui) {
            let shown = toast.safe(&self.cfg.private_words);
            why = format!("{why} (message: {shown})");
        }
        Err(self.cfg.safe_text(&why, "the typed setting"))
    }

    pub(super) fn verify_tier_annotation(
        &mut self,
        label: &str,
        expected: &str,
        model_value: &str,
    ) -> Result<(), String> {
        // The same number in another spelling ("0.5" and "0.50") is the same value.
        debug_check_with(
            "annotation model value",
            &expected,
            &model_value,
            same_value(model_value, expected),
        );
        if !same_value(model_value, expected) {
            return Err(format!(
                "{label} model readback mismatch: expected {expected:?}, observed {model_value:?}"
            ));
        }
        let field = self
            .inspector_form_control(label, uiprobe::AccessibleRole::TextInput)?
            .ok_or_else(|| format!("{label} input is missing"))?;
        let actual = field
            .handle
            .as_ref()
            .and_then(uiprobe::ElementHandle::accessible_value)
            .ok_or_else(|| format!("{label} has no visible value readback"))?;
        debug_check_with(
            "annotation visible value",
            &expected,
            &actual,
            same_value(&actual, expected),
        );
        if !same_value(&actual, expected) {
            return Err(self.cfg.safe_text(
                &format!(
                    "{label} visible readback mismatch: expected {expected:?}, observed {actual:?}"
                ),
                "the annotation readback",
            ));
        }
        Ok(())
    }

    /// Films choosing a material in the Stone tab of the side panel.
    pub(crate) fn film_material(&mut self, name: &str) -> Result<(), String> {
        stone::choose_material(self, name).map_err(|why| {
            let guide = self.ui.global::<GuideModel>();
            format!(
                "{why} (guide hint {:?}, waiting {:?})",
                guide.get_locked_hint(),
                guide.get_current().waiting
            )
        })?;
        self.hold(pacing::FIELD_PAUSE)
    }

    /// Films typing the Girdle Width in the Preform tab and pressing Enter (there is no Apply button).
    pub(crate) fn film_yield(&mut self, girdle_diameter_mm: f64) -> Result<(), String> {
        let editor = self.ui.global::<EditorModel>();
        if editor.get_inspector_tab() != 1 || editor.get_inspector_collapsed() {
            let pill =
                targets::inspector_tab_pill(&self.view(), 1).ok_or("Preform tab is missing")?;
            self.click_and_invoke(&pill)?;
            pump(80);
            if editor.get_inspector_tab() != 1 || editor.get_inspector_collapsed() {
                return Err("Preform tab click did not open the inspector".into());
            }
            self.hold(pacing::STAGE_HOLD)?;
        }
        let text = girdle_diameter_mm.to_string();
        let spot = self
            .input_spot("Girdle Width (mm)")?
            .ok_or("Girdle Width input is missing")?;
        self.click_and_type(&spot, &text)?;
        // There is no Apply Yield Inputs button: Enter (or leaving the field) applies the value.
        self.rec
            .press_keys(self.ui.window(), "Return")
            .map_err(|e| format!("Girdle Width Return:{e:?}"))?;
        pump(100);
        self.require_setting("Girdle Width (mm)", &text, |design| {
            design.girdle_diameter_mm
        })
    }

    /// Films the real mode toggles, including Solid plus either tracing engine.
    pub(crate) fn film_view_mode(&mut self, mode: i32) -> Result<(), String> {
        if !(0..=5).contains(&mode) {
            return Err(format!("unknown view mode {mode}"));
        }
        for _ in 0..3 {
            let shown = self.ui.global::<SolidPreviewModel>().get_view_mode();
            if shown == mode {
                return Ok(());
            }
            // Selected tracer toggles off in a combined view; Solid toggles its overlay.
            // There is no Both button.
            let button = match (mode, shown) {
                (0, 2) => 1,
                (0, 5) => 4,
                (0, _) | (1, 2) | (2, 1) | (4, 5) | (5, 4) => 0,
                (1 | 2, _) => 1,
                (3, _) => 3,
                _ => 4,
            };
            let pill = targets::solid_view_mode_pill(&self.view(), button)
                .ok_or("view-mode pill is missing")?;
            self.click_and_invoke(&pill)?;
            if self.ui.global::<SolidPreviewModel>().get_view_mode() == shown {
                return Err(format!(
                    "view-mode toggle {button} left mode {shown} unchanged"
                ));
            }
        }
        Err(format!("view-mode toggles did not select {mode}"))
    }

    /// Selects the actual tab and requires its state to change through that input.
    pub(crate) fn film_inspector_tab(&mut self, tab: i32) -> Result<(), String> {
        let pill =
            targets::inspector_tab_pill(&self.view(), tab).ok_or("inspector tab is missing")?;
        self.click_and_invoke(&pill)?;
        let shown = self.ui.global::<EditorModel>().get_inspector_tab();
        debug_check("inspector tab after the pill", &tab, &shown);
        if shown != tab {
            return Err(format!("inspector tab did not select {tab}"));
        }
        Ok(())
    }
}

/// The note the design holds for the tier the table has selected.
pub fn selected_tier_note(editor: &EditorModel<'_>) -> slint::SharedString {
    let identity = usize::try_from(editor.get_selected_tier_index())
        .ok()
        .and_then(|row| editor.get_tier_form_identities().row_data(row))
        .unwrap_or_default();
    editor.invoke_saved_tier_annotation(identity, false, editor.get_tier_form_revision())
}
