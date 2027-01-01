//! Where the control of a step is, what the model says about it, and which pane of the short
//! one-pane layout shows.

use super::step_data;
use crate::{EditorModel, GuideModel, GuidePane, GuideStepData, MainWindow, ParametersModel};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_editor::guide::GuideStep;
use slint::{ComponentHandle as _, LogicalSize, ModelRc, VecModel};

/// The targets of the six steps: preform, stone, snap, start cards, library search and none.
const TARGETS: [&str; 6] = [
    "preform_tab",
    "stone_tab",
    "snap_pill",
    "new_design_dialog",
    "library_search",
    "",
];

const PREFORM: i32 = 0;
const SNAP: i32 = 2;
const LIBRARY: i32 = 4;

fn step(target: &str) -> GuideStepData {
    step_data(0, &GuideStep::new("T", "").highlight(target))
}

fn set_steps(ui: &MainWindow) {
    let steps: Vec<GuideStepData> = TARGETS.iter().map(|target| step(target)).collect();
    ui.global::<GuideModel>()
        .set_steps(ModelRc::new(VecModel::from(steps)));
}

#[test]
fn a_step_carries_the_place_of_its_control() {
    let places: Vec<(GuidePane, i32)> = TARGETS
        .iter()
        .map(|target| {
            let data = step(target);
            (data.target_pane, data.target_tab)
        })
        .collect();
    assert_eq!(
        places,
        [
            (GuidePane::SidePanel, 0),
            (GuidePane::SidePanel, 1),
            (GuidePane::Picture, -1),
            (GuidePane::Start, 0),
            (GuidePane::None, -1),
            (GuidePane::None, -1),
        ]
    );
}

#[test]
fn the_open_step_says_its_pane_and_tab() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        set_steps(&ui);
        let guide = ui.global::<GuideModel>();
        let said = || (guide.get_highlight_pane(), guide.get_highlight_tab());
        assert_eq!(said(), (GuidePane::None, -1), "closed");

        guide.set_open(true);
        let editor = ui.global::<EditorModel>();
        for (index, has_design, expected) in [
            (0, false, (GuidePane::SidePanel, 0)),
            (1, false, (GuidePane::SidePanel, 1)),
            (2, false, (GuidePane::Picture, -1)),
            (3, false, (GuidePane::Picture, -1)),
            (3, true, (GuidePane::SidePanel, 0)),
            (4, true, (GuidePane::None, -1)),
            (5, true, (GuidePane::None, -1)),
        ] {
            editor.set_has_design(has_design);
            guide.set_step_index(index);
            assert_eq!(said(), expected, "step {index}, design {has_design}");
        }
    });
}

/// Every way a step and the window can come together, read from the pane on screen.
#[test]
fn the_one_pane_layout_follows_the_lesson() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let resize = |height: f32| {
            ui.window().set_size(LogicalSize::new(900.0, height));
            pump(0);
        };
        let editor = ui.global::<EditorModel>();
        let guide = ui.global::<GuideModel>();
        set_steps(&ui);
        editor.set_enabled(true);
        editor.set_has_design(true);
        resize(600.0);
        let shown = |expected: i32, what: &str| {
            pump(0);
            assert_eq!(editor.get_pane_shown(), expected, "{what}");
        };
        let at = |step: i32| {
            guide.set_step_index(step);
            guide.set_open(true);
        };

        shown(1, "no guide");
        editor.set_has_design(false);
        shown(0, "no design");
        editor.set_has_design(true);
        at(SNAP);
        shown(0, "a step on the picture");
        at(PREFORM);
        shown(1, "a step in the side panel");
        assert_eq!(ui.global::<ParametersModel>().get_panel_tab(), 0);
        at(LIBRARY);
        shown(1, "a step outside both panes");
        at(SNAP);
        pump(0);
        editor.invoke_request_pane(1);
        shown(0, "the step wins over a request");

        guide.set_open(false);
        for (request, expected) in [(0, 0), (1, 1), (-1, 1)] {
            editor.invoke_request_pane(request);
            shown(expected, "a request without a guide");
        }

        resize(900.0);
        shown(-1, "both panes show");
        at(SNAP);
        shown(-1, "both panes show with a step");
        resize(600.0);
        shown(0, "the window became short");

        ui.set_active_tab(2);
        pump(0);
        ui.set_active_tab(0);
        shown(0, "the place was created again");
    });
}
