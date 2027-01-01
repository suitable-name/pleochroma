//! Stage alignment of a guided tutorial step.
//!
//! The window is read in one place (`shown`) and compared with the stage that
//! [`pleochroma_editor::guide::stage_for`] derives for the step, giving one list of moves
//! ([`moves`]). The hint of "Show Me Where" is made from that list, a click carries the list out
//! and compares again. The comparison runs on three occasions: a step is entered, the button is
//! clicked, and what the window shows has changed.

mod moves;

use self::moves::{Move, Picture, Shown};
use super::runtime;
use crate::{
    EditorModel, GuideModel, LibraryModel, MainWindow, OptimizeModel, ParametersModel,
    ViewportModel,
    gui::{
        commands,
        editor::finished_stone::is_another_stone,
        parameters_dock::{PanelTab, show_panel},
    },
};
use pleochroma_editor::guide::{
    InspectorTab, Stage, StageView, TargetPlace, stage_for, target_place,
};
use slint::ComponentHandle;

/// The side panel tab `index` (`ParametersModel.panel_tab`) as the panel's own type.
const fn panel_tab_of(index: i32) -> PanelTab {
    match index {
        0 => PanelTab::Tiers,
        1 => PanelTab::Stone,
        2 => PanelTab::Lighting,
        _ => PanelTab::Render,
    }
}

/// The stage of the step the open guide is on, whether that step waits for an inspector tab,
/// and where its outlined control is. `None`: no guide is open, or the model names no guide of
/// the catalogue.
fn current_stage(ui: &MainWindow) -> Option<(Stage, bool, TargetPlace)> {
    let model = ui.global::<GuideModel>();
    if !model.get_open() {
        return None;
    }
    let index = usize::try_from(model.get_step_index()).ok()?;
    runtime::with_guide(model.get_guide_id().as_str(), |guide| {
        let step = guide.steps.get(index);
        let any_tab = step.is_some_and(|step| step.goal.reads_inspector_tab());
        let place = step
            .and_then(|step| target_place(&step.highlight_target))
            .unwrap_or(TargetPlace::Elsewhere);
        (stage_for(guide, index), any_tab, place)
    })
}

/// What the window shows now, as far as a stage can ask for it. The mirror `shown` of
/// `GuideOverlayLayer` (`ui/components/guide_panel.slint`) holds every property read here.
fn shown(ui: &MainWindow) -> Shown {
    let editor = ui.global::<EditorModel>();
    let parameters = ui.global::<ParametersModel>();
    let design_place = ui.get_active_tab() == commands::TAB_3D;
    Shown {
        design_place,
        pane: Some(editor.get_pane_shown())
            .filter(|pane| design_place && (0..=1).contains(pane)),
        picture: Picture::of(
            is_another_stone(ui.global::<ViewportModel>().get_view_owner()),
            editor.get_has_design(),
        ),
        library_open: !ui.global::<LibraryModel>().get_panel_collapsed(),
        inspector: (!editor.get_inspector_collapsed())
            .then(|| InspectorTab::from_index(editor.get_inspector_tab()))
            .flatten(),
        tier_table_open: !editor.get_tier_table_collapsed(),
        panel: parameters
            .get_open()
            .then(|| panel_tab_of(parameters.get_panel_tab())),
    }
}

/// Sets `GuideModel.stage_mismatched`, and `stage_hint` when the window does not show what the
/// current step asks for. Does nothing while no guide is open.
pub(super) fn check_stage_alignment(ui: &MainWindow) {
    let Some((stage, any_inspector_tab, place)) = current_stage(ui) else {
        return;
    };
    let model = ui.global::<GuideModel>();
    let pane = moves::pane_of(place, ui.global::<EditorModel>().get_has_design());
    let list = moves::moves(&stage, any_inspector_tab, pane, &shown(ui));
    let hint = moves::verdict(model.get_step_done(), model.get_revisiting(), &list);
    let mismatched = hint.is_some();
    if let Some(text) = hint {
        model.set_stage_hint(text.into());
    }
    model.set_stage_mismatched(mismatched);
}

/// Sets the switches the entered step's stage names (Keep the Design's Look). A step that names
/// none leaves them as they are.
pub(super) fn apply_stage_switches(ui: &MainWindow) {
    if let Some(keep) = current_stage(ui).and_then(|(stage, ..)| stage.keep_look) {
        ui.global::<OptimizeModel>().set_keep_look(keep);
    }
}

/// Carries out one move of the list. The place of a Look stage is shown with the event the
/// viewing lessons wait for.
fn carry_out(ui: &MainWindow, stage: &Stage, step: Move) {
    match step {
        Move::ShowDesignPlace => {
            if stage.view == StageView::Look {
                commands::show_design_picture(ui);
            } else {
                commands::show_tab(ui, commands::TAB_3D);
            }
        }
        Move::GiveBackPicture => commands::show_edit_view(ui),
        Move::FoldLibrary => set_library_collapsed(ui, true),
        Move::OpenLibrary => set_library_collapsed(ui, false),
        Move::OpenInspector(tab) => {
            let editor = ui.global::<EditorModel>();
            editor.set_inspector_tab(tab.index());
            editor.set_inspector_collapsed(false);
        }
        Move::UnfoldInspector => ui.global::<EditorModel>().set_inspector_collapsed(false),
        Move::UnfoldTierTable => ui.global::<EditorModel>().set_tier_table_collapsed(false),
        Move::OpenPanel(tab) => show_panel(ui, tab),
        Move::ShowPane(pane) => commands::request_pane(ui, pane),
    }
}

/// Folds or opens the library list and tells the listeners.
fn set_library_collapsed(ui: &MainWindow, collapsed: bool) {
    let library = ui.global::<LibraryModel>();
    library.set_panel_collapsed(collapsed);
    library.invoke_panel_collapsed_changed(collapsed);
}

/// "Show Me Where": carries out the moves of the current step, asks for the pane of the short
/// one-pane layout, reframes the camera, and compares the window with the stage again. Nothing
/// is done for a part that is already as the stage wants it.
pub(super) fn apply_stage(ui: &MainWindow) {
    let Some((stage, any_inspector_tab, place)) = current_stage(ui) else {
        return;
    };
    let pane = moves::pane_of(place, ui.global::<EditorModel>().get_has_design());
    for step in moves::moves(&stage, any_inspector_tab, pane, &shown(ui)) {
        carry_out(ui, &stage, step);
    }

    // The short one-pane layout shows the 3D view or the tier editor, not both. The pane of
    // the step's outlined control wins (`Tab3dContent` reads the guide's target when a pane
    // request arrives); a step without one gets the tier editor when its stage names a part
    // of it, and otherwise keeps the pane (-1).
    commands::request_pane(
        ui,
        if moves::tier_parts(&stage) {
            commands::PANE_TIER_EDITOR
        } else {
            -1
        },
    );

    if let Some((yaw, pitch)) = stage.focus.pose() {
        let _ = crate::gui::render::camera_handles::set_camera_pose(yaw, pitch, None);
    }

    check_stage_alignment(ui);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::editor::guide::launch;
    use pleochroma_cut_ui_units::{Calls, on_ui_thread, pump};
    use pleochroma_editor::guide::{GuideCatalog, viewing_events};
    use slint::{ModelRc, SharedString, VecModel};

    /// Opens step `index` of guide `id` in the model, as the panel would.
    fn at_step(ui: &MainWindow, id: &str, index: i32) {
        let guide = ui.global::<GuideModel>();
        guide.set_open(true);
        guide.set_guide_id(id.into());
        guide.set_step_index(index);
    }

    /// What the check and the click may change: the place, the folds and the tabs.
    fn window_state(ui: &MainWindow) -> (i32, bool, bool, bool, i32, bool, i32) {
        let editor = ui.global::<EditorModel>();
        let panel = ui.global::<ParametersModel>();
        (
            ui.get_active_tab(),
            ui.global::<LibraryModel>().get_panel_collapsed(),
            editor.get_tier_table_collapsed(),
            editor.get_inspector_collapsed(),
            editor.get_inspector_tab(),
            panel.get_open(),
            panel.get_panel_tab(),
        )
    }

    /// The tour's tier table step on a window with parts missing, then a library step.
    fn check_folded_parts(ui: &MainWindow) {
        let guide = ui.global::<GuideModel>();
        let editor = ui.global::<EditorModel>();
        let library = ui.global::<LibraryModel>();
        let panel = ui.global::<ParametersModel>();

        at_step(ui, "welcome-tour", 3);
        editor.set_tier_table_collapsed(true);
        editor.set_inspector_collapsed(true);
        library.set_panel_collapsed(false);
        panel.invoke_show_panel(2);
        ui.set_active_tab(1);
        check_stage_alignment(ui);
        assert!(guide.get_stage_mismatched());
        assert_eq!(
            guide.get_stage_hint().as_str(),
            "Go to the Design place, fold the library list, unfold the tier table and open \
             the side panel's Tiers tab"
        );
        apply_stage(ui);
        // The one-pane layout takes the pane request in a change handler; the window's mirror
        // of what is shown then compares again.
        pump(0);
        check_stage_alignment(ui);
        assert_eq!(ui.get_active_tab(), 0);
        assert!(library.get_panel_collapsed());
        assert!(!editor.get_tier_table_collapsed());
        assert_eq!(panel.get_panel_tab(), 0);
        assert!(panel.get_open());
        assert!(editor.get_inspector_collapsed(), "the stage names no tab");
        assert!(!guide.get_stage_mismatched());

        at_step(ui, "library-search", 0);
        library.set_panel_collapsed(true);
        check_stage_alignment(ui);
        assert_eq!(guide.get_stage_hint().as_str(), "Open the library list");
        apply_stage(ui);
        assert!(!library.get_panel_collapsed());
        assert!(!guide.get_stage_mismatched());
    }

    /// The inspector step while a library design holds the picture of an open design.
    fn check_lent_picture(ui: &MainWindow) {
        let guide = ui.global::<GuideModel>();
        let editor = ui.global::<EditorModel>();
        let viewport = ui.global::<ViewportModel>();

        at_step(ui, "welcome-tour", 4);
        ui.global::<LibraryModel>().set_panel_collapsed(true);
        editor.set_inspector_tab(4);
        editor.set_has_design(true);
        viewport.set_view_owner(2);
        check_stage_alignment(ui);
        assert_eq!(
            guide.get_stage_hint().as_str(),
            "Show your own design and open the inspector's Tier tab"
        );
        apply_stage(ui);
        assert_eq!(editor.get_inspector_tab(), 0);
        assert!(!editor.get_inspector_collapsed());
        assert!(guide.get_stage_mismatched(), "the owner has not changed yet");
        assert_eq!(guide.get_stage_hint().as_str(), "Show your own design");
        viewport.set_view_owner(1);
        check_stage_alignment(ui);
        assert!(!guide.get_stage_mismatched());
    }

    /// A step past the end has an empty stage; a negative index, an unknown guide and a closed
    /// guide have none.
    fn check_no_stage(ui: &MainWindow) {
        let guide = ui.global::<GuideModel>();
        for case in 0..4 {
            guide.set_stage_mismatched(true);
            match case {
                0 => guide.set_step_index(99),
                1 => guide.set_step_index(-1),
                2 => {
                    guide.set_step_index(4);
                    guide.set_guide_id("nobody".into());
                }
                _ => {
                    guide.set_guide_id("welcome-tour".into());
                    guide.set_open(false);
                }
            }
            let before = window_state(ui);
            check_stage_alignment(ui);
            apply_stage(ui);
            assert_eq!(window_state(ui), before, "case {case}");
            assert_eq!(guide.get_stage_mismatched(), case != 0, "case {case}");
        }
    }

    /// A step that waits for a tab only asks for the inspector to be unfolded.
    fn check_folded_inspector(ui: &MainWindow) {
        let guide = ui.global::<GuideModel>();
        let editor = ui.global::<EditorModel>();
        at_step(ui, "solving-preform", 0);
        editor.set_has_design(false);
        ui.global::<ViewportModel>().set_view_owner(0);
        ui.set_active_tab(0);
        ui.global::<LibraryModel>().set_panel_collapsed(true);
        ui.global::<ParametersModel>().invoke_show_panel(0);
        editor.set_inspector_collapsed(true);
        let tab = editor.get_inspector_tab();
        check_stage_alignment(ui);
        assert_eq!(guide.get_stage_hint().as_str(), "Unfold the inspector");
        apply_stage(ui);
        assert!(!editor.get_inspector_collapsed());
        assert_eq!(editor.get_inspector_tab(), tab);
        assert!(!guide.get_stage_mismatched());
    }

    #[test]
    fn the_check_and_the_click_read_the_same_window() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            check_folded_parts(&ui);
            check_lent_picture(&ui);
            check_no_stage(&ui);
            check_folded_inspector(&ui);
        });
    }

    #[test]
    fn a_locked_look_step_still_brings_the_design_place_back() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let catalog = GuideCatalog::new();
            let lesson = catalog.get("viewing-live-render").expect("the lesson exists");
            let guide = ui.global::<GuideModel>();
            let events = Calls::<SharedString>::default();
            guide.on_event(events.sink());
            at_step(&ui, "viewing-live-render", 0);
            guide.set_steps(ModelRc::new(VecModel::from(vec![launch::step_data(
                0,
                &lesson.steps[0],
            )])));
            assert!(!guide.invoke_allows_view_tabs(), "the step locks the places");

            for place in [1, 2] {
                ui.set_active_tab(place);
                check_stage_alignment(&ui);
                let hint = guide.get_stage_hint();
                assert!(hint.starts_with("Go to the Design place"), "{hint}");
                apply_stage(&ui);
                assert_eq!(ui.get_active_tab(), 0, "from place {place}");
                assert!(!guide.get_stage_mismatched());
                assert_eq!(
                    events.take(),
                    [SharedString::from(viewing_events::LIVE_RENDER_OPENED)]
                );
                apply_stage(&ui);
                assert!(events.take().is_empty(), "the place did not change");
            }
        });
    }

    #[test]
    fn the_look_switch_follows_the_stage() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let catalog = GuideCatalog::new();
            let lesson = catalog
                .get("optimizing-optimize")
                .expect("the lesson exists");
            let at = (0..lesson.steps.len())
                .find(|&index| stage_for(lesson, index).keep_look.is_some())
                .expect("a step names the switch");
            let wanted = stage_for(lesson, at).keep_look == Some(true);
            let at = i32::try_from(at).expect("a short lesson");
            let optimize = ui.global::<OptimizeModel>();
            for start in [false, true] {
                optimize.set_keep_look(start);
                at_step(&ui, "optimizing-optimize", at);
                apply_stage_switches(&ui);
                assert_eq!(optimize.get_keep_look(), wanted, "from {start}");

                // "Show Me Where" does not undo what the learner switched during the step.
                optimize.set_keep_look(start);
                apply_stage(&ui);
                assert_eq!(optimize.get_keep_look(), start, "after the click");

                at_step(&ui, "optimizing-optimize", at - 1);
                apply_stage_switches(&ui);
                assert_eq!(optimize.get_keep_look(), start, "the step before");

                at_step(&ui, "welcome-tour", 0);
                apply_stage_switches(&ui);
                assert_eq!(optimize.get_keep_look(), start, "another guide");

                at_step(&ui, "optimizing-optimize", at);
                ui.global::<GuideModel>().set_open(false);
                apply_stage_switches(&ui);
                assert_eq!(optimize.get_keep_look(), start, "no guide");
            }
        });
    }
}
