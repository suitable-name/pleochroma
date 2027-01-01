//! The window of a command as a whole: when it opens, when it closes itself and what it says
//! when it cannot be used.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle as _;

use super::super::{
    open::{OpenRequest, finish_open, refuse_material, show_opening, start_open},
    setup::setup_explore_command_callbacks,
    types::{
        BUSY_TEXT, Command, NO_TIER_TEXT, OpenResult, STALE_TEXT, STATUS_OPENING, STATUS_REFUSED,
        UNREADABLE_TEXT,
    },
    window::{
        close_session, design_moved, lost_its_preview, release_window_state, window_is_open,
    },
};
use crate::{
    EditorModel, MainWindow, MessageModel, PathBuilderModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{state::EditorState, stone_preview::PreviewStatus},
        messages::MessageKind,
        solid_preview::preview_state::{NullSink, SolidLastSolved, SolidPreviewState},
    },
};

/// The app's window with the commands wired over `state` and its messages installed.
fn wired(state: &Rc<RefCell<EditorState>>) -> MainWindow {
    let ui = MainWindow::new().expect("the main window builds");
    crate::gui::messages::install(&ui);
    setup_explore_command_callbacks(
        &ui,
        state,
        &Arc::new(Mutex::new(RenderContext::default())),
        &SolidPreviewState::new(Arc::new(NullSink)),
        &SolidLastSolved::default(),
    );
    ui
}

fn newest(ui: &MainWindow) -> (String, String) {
    let messages = ui.global::<MessageModel>();
    (
        messages.get_text().to_string(),
        messages.get_kind().to_string(),
    )
}

fn info(text: &str) -> (String, String) {
    (text.to_owned(), MessageKind::Info.as_slint().to_string())
}

fn release() {
    release_window_state();
    crate::gui::window_local::release_all();
}

#[test]
fn the_panel_closes_only_when_a_ready_preview_is_gone() {
    let statuses = [
        PreviewStatus::Off,
        PreviewStatus::Solving,
        PreviewStatus::Shown,
        PreviewStatus::OtherView,
    ];
    for ready in [None, Some(false), Some(true)] {
        for status in statuses {
            assert_eq!(
                lost_its_preview(ready, status),
                ready == Some(true) && status == PreviewStatus::Off,
                "{ready:?} {status:?}"
            );
        }
    }
}

#[test]
fn opening_brings_the_picture_up_and_closing_goes_back() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window builds");
        let builder = ui.global::<PathBuilderModel>();
        let editor = ui.global::<EditorModel>();
        show_opening(&ui, Command::Split);
        assert_eq!(builder.get_builder_kind(), 3);
        assert_eq!(builder.get_builder_status(), STATUS_OPENING);
        assert_eq!(builder.get_builder_title(), "Split Tier");
        assert_eq!(editor.get_pane_request(), 0);
        assert!(editor.get_pane_temporary());

        // The pane the view left.
        editor.set_pane_return(1);
        close_session(&ui, false);
        assert_eq!(builder.get_builder_kind(), 0);
        assert_eq!(editor.get_pane_request(), 1);
        assert!(!editor.get_pane_temporary());

        editor.set_pane_return(1);
        editor.set_pane_temporary(true);
        close_session(&ui, false);
        assert!(editor.get_pane_temporary());
        assert_eq!(editor.get_pane_return(), 1);
        release();
    });
}

#[test]
fn a_change_of_the_design_closes_the_window_in_every_state() {
    assert!(!window_is_open(0));
    assert!(window_is_open(1));
    assert!(window_is_open(4));
    on_ui_thread(|| {
        let ui = wired(&Rc::new(RefCell::new(EditorState::fresh())));
        let builder = ui.global::<PathBuilderModel>();
        let editor = ui.global::<EditorModel>();

        builder.set_builder_kind(1);
        builder.set_builder_status(STATUS_REFUSED);
        builder.set_builder_refusal("No such material.".into());
        design_moved(&ui);
        assert_eq!(builder.get_builder_kind(), 0);
        assert_eq!(builder.get_builder_refusal(), "");

        show_opening(&ui, Command::Split);
        design_moved(&ui);
        assert_eq!(builder.get_builder_kind(), 0);
        assert!(!editor.get_pane_temporary());

        editor.set_pane_request(1);
        design_moved(&ui);
        assert_eq!(editor.get_pane_request(), 1);
        release();
    });
}

#[test]
fn a_command_without_its_tier_opens_no_window() {
    on_ui_thread(|| {
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        let ui = wired(&state);
        let builder = ui.global::<PathBuilderModel>();
        let editor = ui.global::<EditorModel>();
        let closed = |row: u8| {
            assert_eq!(builder.get_builder_kind(), 0, "row {row}");
            assert!(!editor.get_pane_temporary(), "row {row}");
        };

        start_open(&ui, Command::Split, -1);
        closed(1);
        assert_eq!(newest(&ui), info(NO_TIER_TEXT));

        let held = state.borrow_mut();
        start_open(&ui, Command::Culet, -1);
        drop(held);
        closed(2);
        assert_eq!(newest(&ui), info(BUSY_TEXT));

        start_open(&ui, Command::Merge, 0);
        closed(3);
        assert_eq!(newest(&ui), info(NO_TIER_TEXT));
        release();
    });
}

#[test]
fn a_refusal_reads_in_the_window_whoever_opened_it() {
    on_ui_thread(|| {
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        let ui = wired(&state);
        let model = ui.global::<PathBuilderModel>();
        let request = OpenRequest {
            command: Command::Culet,
            tier: 0,
            design_id: state.borrow().current_design_id(),
        };
        let refusal = || {
            (
                model.get_builder_kind(),
                model.get_builder_status(),
                model.get_builder_refusal().to_string(),
            )
        };

        finish_open(&ui, request.clone(), None, OpenResult::Unreadable);
        assert_eq!(refusal(), (1, STATUS_REFUSED, UNREADABLE_TEXT.to_owned()));
        assert_eq!(newest(&ui).0, "");

        refuse_material(&ui, &request, "No such material.");
        assert_eq!(refusal(), (1, STATUS_REFUSED, "No such material.".to_owned()));
        assert_eq!(newest(&ui).0, "");

        // The window was made for another design than the open one.
        let moved = OpenRequest {
            design_id: EditorState::fresh().current_design_id(),
            ..request
        };
        finish_open(&ui, moved, None, OpenResult::Unreadable);
        assert_eq!(model.get_builder_kind(), 0);
        assert_eq!(newest(&ui), info(STALE_TEXT));
        release();
    });
}
