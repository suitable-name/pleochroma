//! Stage alignment detection and execution for guided tutorial steps.
//!
//! Evaluates whether the user's current view, panel visibility, inspector tab, and
//! accordion sections match the requirements derived by [`pleochroma_editor::guide::stage_for`].
//! When mismatched, informs [`GuideModel`] so the "Show Me Where" button can appear with
//! a contextual hint. When clicked, [`apply_stage`] navigates the application to the
//! expected stage.

use super::runtime;
use crate::{
    EditorModel, GuideModel, LibraryModel, MainWindow, ParametersModel, ViewportModel,
    gui::{
        commands,
        parameters_dock::{PanelTab, show_panel},
    },
};
use pleochroma_editor::guide::{LibraryPanel, StageView, stage_for};
use slint::ComponentHandle;

/// Human-readable label for inspector tab `tab`.
const fn inspector_tab_name(tab: i32) -> &'static str {
    match tab {
        0 => "Tier inspector",
        1 => "Preform inspector",
        2 => "Optimize inspector",
        3 => "Schedule inspector",
        4 => "History inspector",
        _ => "inspector",
    }
}

/// Human-readable label for parameters tab `tab` of the side panel.
fn parameters_tab_name(tab: &str) -> &'static str {
    match tab {
        "stone" => "Stone parameters",
        "lighting" => "Lighting parameters",
        "render_output" => "Render parameters",
        _ => "parameters",
    }
}

/// The side panel tab (`ParametersModel.panel_tab`) of the parameters tab named `tab`.
fn look_tab_index(tab: &str) -> i32 {
    match tab {
        "lighting" => PanelTab::Lighting as i32,
        "render_output" => PanelTab::Render as i32,
        _ => PanelTab::Stone as i32,
    }
}

/// The side panel tab `index` (`ParametersModel.panel_tab`) as the panel's own type.
const fn panel_tab_of(index: i32) -> PanelTab {
    match index {
        0 => PanelTab::Tiers,
        1 => PanelTab::Stone,
        2 => PanelTab::Lighting,
        _ => PanelTab::Render,
    }
}

/// What a stage needs of the side panel.
#[derive(Debug, PartialEq, Eq)]
enum PanelNeed {
    /// The stage does not care which tab is open.
    Nothing,
    /// This tab (`ParametersModel.panel_tab`), unfolded.
    Exactly(i32),
    /// Any of the three look tabs (Stone, Lighting, Render), unfolded.
    AnyLookTab,
}

/// The side panel tab a stage needs. A stage that names a parameters tab wants it; otherwise a
/// stage that asks for the Tiers view or has its controls in the tier editor wants the Tiers tab,
/// and one that asks for the Look view wants a look tab.
fn panel_need(
    tiers_stage: bool,
    look_stage: bool,
    parameters_tab: Option<&str>,
    tier_editor_stage: bool,
) -> PanelNeed {
    let fallback = if tiers_stage || tier_editor_stage {
        PanelNeed::Exactly(PanelTab::Tiers as i32)
    } else if look_stage {
        PanelNeed::AnyLookTab
    } else {
        PanelNeed::Nothing
    };
    parameters_tab.map_or(fallback, |tab| PanelNeed::Exactly(look_tab_index(tab)))
}

/// Capitalizes the first character of string `s`.
fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}

/// Joins the required staging actions into one hint sentence.
fn format_hint(actions: &[String]) -> String {
    match actions.len() {
        0 => String::new(),
        1 => capitalize(&actions[0]),
        2 => format!("{} & {}", capitalize(&actions[0]), actions[1]),
        _ => {
            let (last, head) = actions.split_last().unwrap();
            let mut formatted = Vec::with_capacity(head.len());
            for (i, action) in head.iter().enumerate() {
                if i == 0 {
                    formatted.push(capitalize(action));
                } else {
                    formatted.push(action.clone());
                }
            }
            format!("{} & {last}", formatted.join(", "))
        }
    }
}

/// Checks whether current application state matches the stage required for the current guide step.
///
/// If mismatched, sets `GuideModel.stage_mismatched` to `true` and a descriptive `stage_hint`.
/// If aligned, resets `GuideModel.stage_mismatched` to `false`.
pub(super) fn check_stage_alignment(ui: &MainWindow) {
    let guide_model = ui.global::<GuideModel>();
    if !guide_model.get_open() {
        return;
    }

    let guide_id = guide_model.get_guide_id();
    let step_index = guide_model.get_step_index();
    let Ok(step_index) = usize::try_from(step_index) else {
        return;
    };

    let Some(guide) = runtime::guide(guide_id.as_str()) else {
        return;
    };
    let wanted = stage_for(&guide, step_index);

    let active_tab = ui.get_active_tab();
    let is_edit = active_tab == 0 && ui.global::<ViewportModel>().get_view_owner() == 1;
    let in_design_place = active_tab == 0;
    let library_collapsed = ui.global::<LibraryModel>().get_panel_collapsed();

    let editor = ui.global::<EditorModel>();
    let inspector_tab = editor.get_inspector_tab();
    let inspector_collapsed = editor.get_inspector_collapsed();
    let tier_table_collapsed = editor.get_tier_table_collapsed();
    let settings_collapsed = editor.get_settings_collapsed();

    let params = ui.global::<ParametersModel>();
    let params_open = params.get_open();
    let params_tab = params.get_panel_tab();

    let mut actions = Vec::new();

    // 1. View alignment
    match wanted.view {
        StageView::Tiers => {
            if !is_edit {
                actions.push("show your own design".to_string());
            }
        }
        StageView::Look => {
            if !in_design_place {
                actions.push("go to the Design place".to_string());
            }
        }
        StageView::Either => {}
    }

    // 2. Library panel alignment
    match wanted.library {
        LibraryPanel::Hidden => {
            if !library_collapsed {
                actions.push("hide Library panel".to_string());
            }
        }
        LibraryPanel::Shown => {
            if library_collapsed {
                actions.push("open Library panel".to_string());
            }
        }
        LibraryPanel::Keep => {}
    }

    // 3. Inspector tab and collapsed state
    if let Some(t) = wanted.inspector_tab
        && (!is_edit || inspector_collapsed || inspector_tab != t)
    {
        actions.push(format!("open {}", inspector_tab_name(t)));
    }

    // 4. Accordion sections
    if wanted.expand_tier_table && tier_table_collapsed {
        actions.push("expand Tier Table".to_string());
    }

    if wanted.expand_settings && settings_collapsed {
        actions.push("open Design Settings".to_string());
    }

    // 5. Side panel
    let tier_editor_stage =
        wanted.inspector_tab.is_some() || wanted.expand_tier_table || wanted.expand_settings;
    match panel_need(
        matches!(wanted.view, StageView::Tiers),
        matches!(wanted.view, StageView::Look),
        wanted.parameters_tab,
        tier_editor_stage,
    ) {
        PanelNeed::Exactly(index) => {
            if !params_open || params_tab != index {
                actions.push(wanted.parameters_tab.map_or_else(
                    || "open the Tiers tab".to_string(),
                    |tab| format!("open {}", parameters_tab_name(tab)),
                ));
            }
        }
        PanelNeed::AnyLookTab => {
            if !params_open || params_tab == PanelTab::Tiers as i32 {
                actions.push(format!("open {}", parameters_tab_name("stone")));
            }
        }
        PanelNeed::Nothing => {}
    }

    if actions.is_empty() {
        guide_model.set_stage_mismatched(false);
    } else {
        let hint = format_hint(&actions);
        guide_model.set_stage_mismatched(true);
        guide_model.set_stage_hint(hint.into());
    }
}

/// Whether a stage that pins no view still needs the Design place on screen: its controls are in
/// the tier editor (inspector, tier table, design settings) or in the side panel, and both live
/// on the Design place only.
const fn needs_3d_tab(tier_editor_stage: bool, parameters_stage: bool) -> bool {
    tier_editor_stage || parameters_stage
}

/// Navigates the application UI to align with the current step's required stage.
///
/// Switches view tabs, toggles library panel visibility, selects inspector tabs,
/// expands required accordions, opens parameters tabs, asks for the pane of the short
/// one-pane layout, and reframes the camera. Nothing is fired for a part that is already
/// as the stage wants it.
pub(super) fn apply_stage(ui: &MainWindow) {
    let guide_model = ui.global::<GuideModel>();
    if !guide_model.get_open() {
        return;
    }

    let guide_id = guide_model.get_guide_id();
    let step_index = guide_model.get_step_index();
    let Ok(step_index) = usize::try_from(step_index) else {
        return;
    };

    let Some(guide) = runtime::guide(guide_id.as_str()) else {
        return;
    };
    let wanted = stage_for(&guide, step_index);

    // 1. View transition, through the helpers the palette and the buttons use: they fire the
    // tab callback only when something changes (a second "Show Me Where" must not re-raise
    // the "design picture opened" event), and showing the Tiers view gives the picture back to the design. A
    // stage that names no view but has its controls in the inspector or the side panel still
    // needs the Design place, where both live; that tab is never locked by a guide.
    let tier_editor_stage =
        wanted.inspector_tab.is_some() || wanted.expand_tier_table || wanted.expand_settings;
    match wanted.view {
        StageView::Tiers => commands::show_edit_view(ui),
        StageView::Look => {
            if guide_model.invoke_allows_view_tabs() && !commands::edit_view_showing(ui) {
                commands::show_design_picture(ui);
            }
        }
        StageView::Either => {
            if needs_3d_tab(tier_editor_stage, wanted.parameters_tab.is_some()) {
                commands::show_tab(ui, commands::TAB_3D);
            }
        }
    }

    // 2. Library panel
    let library = ui.global::<LibraryModel>();
    match wanted.library {
        LibraryPanel::Hidden => {
            if !library.get_panel_collapsed() {
                library.set_panel_collapsed(true);
                library.invoke_panel_collapsed_changed(true);
            }
        }
        LibraryPanel::Shown => {
            if library.get_panel_collapsed() {
                library.set_panel_collapsed(false);
                library.invoke_panel_collapsed_changed(false);
            }
        }
        LibraryPanel::Keep => {}
    }

    // 3. Inspector
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_collapsed(false);
    if let Some(t) = wanted.inspector_tab {
        editor.set_inspector_tab(t);
    }
    if wanted.expand_tier_table {
        editor.set_tier_table_collapsed(false);
    }
    if wanted.expand_settings {
        editor.set_settings_collapsed(false);
    }
    // The short one-pane layout shows the 3D view or the tier editor, not both. The pane of
    // the step's outlined control wins (`Tab3dContent` reads the guide's target when a pane
    // request arrives); a step without one gets the tier editor when its stage names a part
    // of it, and otherwise keeps the pane (-1).
    commands::request_pane(
        ui,
        if tier_editor_stage {
            commands::PANE_TIER_EDITOR
        } else {
            -1
        },
    );

    // 4. Side panel, through the one helper that opens its tabs
    let parameters = ui.global::<ParametersModel>();
    let (panel_open, panel_tab) = (parameters.get_open(), parameters.get_panel_tab());
    match panel_need(
        matches!(wanted.view, StageView::Tiers),
        matches!(wanted.view, StageView::Look),
        wanted.parameters_tab,
        tier_editor_stage,
    ) {
        PanelNeed::Exactly(index) => {
            if !panel_open || panel_tab != index {
                show_panel(ui, panel_tab_of(index));
            }
        }
        PanelNeed::AnyLookTab => {
            if !panel_open || panel_tab == PanelTab::Tiers as i32 {
                show_panel(ui, PanelTab::Stone);
            }
        }
        PanelNeed::Nothing => {}
    }

    // 5. Camera reframe
    if let Some((yaw, pitch)) = wanted.focus.pose() {
        let _ = crate::gui::render::camera_handles::set_camera_pose(yaw, pitch, None);
    }

    // 6. Mark aligned
    guide_model.set_stage_mismatched(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stage_without_a_view_needs_the_3d_tab_for_tier_editor_and_parameters_targets() {
        assert!(needs_3d_tab(true, false));
        assert!(needs_3d_tab(false, true));
        assert!(needs_3d_tab(true, true));
        // A dialog or preference step: wherever the learner is.
        assert!(!needs_3d_tab(false, false));
    }

    #[test]
    fn capitalize_handles_empty_and_casing() {
        assert_eq!(capitalize(""), "");
        assert_eq!(capitalize("open Tier inspector"), "Open Tier inspector");
        assert_eq!(capitalize("Show your own design"), "Show your own design");
    }

    #[test]
    fn format_hint_single_action() {
        let actions = vec!["open Preform inspector".to_string()];
        assert_eq!(format_hint(&actions), "Open Preform inspector");

        let actions = vec!["expand Tier Table".to_string()];
        assert_eq!(format_hint(&actions), "Expand Tier Table");

        let actions = vec!["go to the Design place".to_string()];
        assert_eq!(format_hint(&actions), "Go to the Design place");
    }

    #[test]
    fn format_hint_two_actions() {
        let actions = vec![
            "show your own design".to_string(),
            "open Tier inspector".to_string(),
        ];
        assert_eq!(
            format_hint(&actions),
            "Show your own design & open Tier inspector"
        );
    }

    #[test]
    fn format_hint_three_actions() {
        let actions = vec![
            "show your own design".to_string(),
            "hide Library panel".to_string(),
            "open Tier inspector".to_string(),
        ];
        assert_eq!(
            format_hint(&actions),
            "Show your own design, hide Library panel & open Tier inspector"
        );
    }

    #[test]
    fn a_stage_names_the_side_panel_tab_it_needs() {
        // A named parameters tab wins over the view.
        assert_eq!(
            panel_need(true, false, Some("lighting"), true),
            PanelNeed::Exactly(2)
        );
        assert_eq!(
            panel_need(false, true, Some("render_output"), false),
            PanelNeed::Exactly(3)
        );
        // The Tiers view and the tier editor's parts live on the Tiers tab.
        assert_eq!(panel_need(true, false, None, false), PanelNeed::Exactly(0));
        assert_eq!(panel_need(false, false, None, true), PanelNeed::Exactly(0));
        // The Look view wants a look tab; a stage without a view wants nothing.
        assert_eq!(panel_need(false, true, None, false), PanelNeed::AnyLookTab);
        assert_eq!(panel_need(false, false, None, false), PanelNeed::Nothing);
        assert_eq!(look_tab_index("stone"), 1);
    }

    #[test]
    fn inspector_and_parameter_tab_names() {
        assert_eq!(inspector_tab_name(0), "Tier inspector");
        assert_eq!(inspector_tab_name(1), "Preform inspector");
        assert_eq!(inspector_tab_name(2), "Optimize inspector");
        assert_eq!(inspector_tab_name(3), "Schedule inspector");
        assert_eq!(inspector_tab_name(4), "History inspector");

        assert_eq!(parameters_tab_name("stone"), "Stone parameters");
        assert_eq!(parameters_tab_name("lighting"), "Lighting parameters");
        assert_eq!(parameters_tab_name("render_output"), "Render parameters");
    }
}
