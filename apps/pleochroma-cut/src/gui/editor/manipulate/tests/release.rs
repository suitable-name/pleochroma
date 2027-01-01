//! What a release leaves behind: of a released window nothing of the manipulation session,
//! of a released drag the handles on the facet as it is now.

use super::stage::{Stage, brilliant};
use super::super::{CTX, SESSION, Shared, crystal_axis_overlay, on_frame_landed};
use crate::{
    EditorModel, ManipulateModel, MessageModel,
    gui::{
        editor::state::EditorState,
        solid_preview::preview_state::{PreviewFrame, PreviewSink, SolidPreviewState},
    },
};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_editor::manipulate::text;
use slint::ComponentHandle as _;
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

/// Whether two logical positions are the same to a hundredth of a pixel.
fn same(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
}

/// A stage with Crown Main selected and its angle handle dragged 25 px, the frame of the step
/// landed. Returns the anchor at the press.
fn dragged_stage() -> (Stage, (f32, f32)) {
    let stage = Stage::new("Diamond");
    stage.select(2);
    stage.land();
    let start = stage.anchor();
    let (tip, pulled) = stage.angle_pull(25.0);
    let model = stage.ui.global::<ManipulateModel>();
    model.invoke_drag_begin(0, tip.0, tip.1);
    model.invoke_drag_move(pulled.0, pulled.1, false);
    pump(16);
    stage.land();
    assert!(same(stage.anchor(), start), "the drag holds the handles");
    (stage, start)
}

/// Lands one more redraw frame of the design as it is.
fn land_redraw(stage: &Stage) {
    let generation = stage.ctx.state.borrow().current_generation();
    on_frame_landed(&stage.ui, generation, false);
}

#[test]
fn the_handles_sit_on_the_facet_after_a_release_at_rest() {
    on_ui_thread(|| {
        let (stage, start) = dragged_stage();
        let model = stage.ui.global::<ManipulateModel>();
        model.invoke_drag_end();
        let released = stage.anchor();
        land_redraw(&stage);
        assert!(same(released, stage.anchor()), "{released:?}");
        assert!(
            (released.0 - start.0).hypot(released.1 - start.1) > 1.0,
            "{start:?} {released:?}"
        );
        assert!(!model.get_dragging());
        assert_eq!(model.get_hovered_handle(), -1);
        assert!(model.get_handles_visible());
    });
}

#[test]
fn a_cancelled_and_a_stopped_drag_place_the_handles_too() {
    on_ui_thread(|| {
        let (stage, start) = dragged_stage();
        let model = stage.ui.global::<ManipulateModel>();
        model.invoke_drag_cancel();
        let angle = stage.ctx.state.borrow().design.tiers[2].angle_deg;
        assert!((angle - 34.5).abs() < 1e-9, "{angle}");
        assert!(!model.get_dragging());
        assert!(model.get_handles_visible());
        stage.land();
        assert!(same(stage.anchor(), start), "{:?}", stage.anchor());
    });
    on_ui_thread(|| {
        let (stage, _) = dragged_stage();
        let model = stage.ui.global::<ManipulateModel>();
        stage
            .ctx
            .state
            .borrow_mut()
            .set_tier_angle(5, -40.0, Duration::from_secs(9))
            .expect("an edit from outside");
        stage.replan();
        stage.land();
        let (_, further) = stage.angle_pull(40.0);
        model.invoke_drag_move(further.0, further.1, false);
        pump(16);
        assert!(!model.get_dragging());
        assert_eq!(
            stage.ui.get_toast_message().as_str(),
            text::DRAG_DESIGN_MOVED_TOAST
        );
        let stopped = stage.anchor();
        land_redraw(&stage);
        assert!(same(stopped, stage.anchor()), "{stopped:?}");
    });
}

/// What happens to the held angle handle once another design is open.
#[derive(Clone, Copy, Debug)]
enum After {
    Move,
    Release,
    Cancel,
    /// Escape on a handle that was pressed and never moved.
    CancelUnmoved,
}

#[test]
fn a_design_opened_during_a_facet_drag_stops_it_without_naming_undo() {
    for after in [
        After::Move,
        After::Release,
        After::Cancel,
        After::CancelUnmoved,
    ] {
        on_ui_thread(move || {
            let stage = Stage::new("Diamond");
            stage.select(2);
            stage.land();
            let mut other = brilliant();
            other.tiers[2].angle_deg = 30.0;
            other.material.name = Some("Diamond".to_owned());
            let model = stage.ui.global::<ManipulateModel>();
            let (tip, pulled) = stage.angle_pull(25.0);
            let (_, further) = stage.angle_pull(60.0);
            model.invoke_drag_begin(0, tip.0, tip.1);
            assert!(model.get_dragging(), "{after:?}");
            if !matches!(after, After::CancelUnmoved) {
                model.invoke_drag_move(pulled.0, pulled.1, false);
                pump(16);
                stage.land();
            }
            stage.open_another(other);
            let noted = || {
                let editor = stage.ctx.state.borrow();
                (format!("{:?}", editor.design), editor.current_generation())
            };
            let opened = noted();

            match after {
                After::Move => {
                    model.invoke_drag_move(further.0, further.1, false);
                    pump(16);
                }
                After::Release => model.invoke_drag_end(),
                After::Cancel | After::CancelUnmoved => model.invoke_drag_cancel(),
            }

            let said = stage.ui.global::<MessageModel>();
            let expected = if matches!(after, After::CancelUnmoved) {
                ""
            } else {
                "Another design was opened during the drag, so the drag stopped."
            };
            assert_eq!(said.get_text().as_str(), expected, "{after:?}");
            assert_eq!(said.get_kind().as_str(), "info", "{after:?}");
            assert!(!model.get_dragging(), "{after:?}");
            assert_eq!(noted(), opened, "{after:?}");
            assert_eq!(
                stage.ctx.state.borrow().history().len_undo(),
                0,
                "{after:?}"
            );
        });
    }
}

#[test]
fn a_release_without_a_selection_hides_the_handles() {
    on_ui_thread(|| {
        let (stage, _) = dragged_stage();
        let model = stage.ui.global::<ManipulateModel>();
        stage
            .ui
            .global::<EditorModel>()
            .set_selected_tier_index(-1);
        model.invoke_drag_end();
        assert!(!model.get_handles_visible());
        assert_eq!(model.get_hint_text().as_str(), "");
    });
}

struct NullSink;

impl PreviewSink for NullSink {
    fn apply(&self, _: PreviewFrame) {}
}

#[test]
fn a_released_window_leaves_no_manipulate_session_ctx_or_drag_state() {
    SESSION.with_mut(|session| session.hover_hint_active = true);
    CTX.set(Some(Shared {
        state: Rc::new(RefCell::new(EditorState::fresh())),
        render_ctx: Arc::default(),
        preview_state: SolidPreviewState::new(Arc::new(NullSink)),
        solid_last_solved: Arc::default(),
        geometry: Arc::default(),
        pick: Arc::default(),
        facet_owners: Arc::default(),
    }));
    assert!(CTX.peek(Option::is_some));
    crystal_axis_overlay::hold_drag_for_test();
    assert!(crystal_axis_overlay::drag_is_held());
    // `held()` never names the session or the drag, so the registered holders are read.
    let holders = ["manipulate SESSION", "crystal_axis_overlay DRAG"];
    let registered = |suffix: &str| {
        crate::gui::window_local::registered()
            .iter()
            .any(|name| name.ends_with(suffix))
    };
    for suffix in holders {
        assert!(registered(suffix), "{suffix}");
    }

    crate::gui::window_local::release_all();

    assert!(
        !SESSION.peek(|session| session.hover_hint_active),
        "the session was replaced by a fresh one"
    );
    assert!(
        CTX.peek(Option::is_none),
        "the shared handles are gone"
    );
    assert!(
        !crystal_axis_overlay::drag_is_held(),
        "the axis drag was dropped"
    );
    for suffix in holders {
        assert!(!registered(suffix), "{suffix}");
    }
}
