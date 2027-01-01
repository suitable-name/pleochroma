//! A drag gesture's queued sample never outlives its gesture. What the
//! gesture itself holds is tested in `pleochroma-editor`.

use super::stage::Stage;
use crate::{
    ManipulateModel, MessageModel,
    gui::editor::edit_intent::{EditIntent, EditIntentQueue},
};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_editor::manipulate::{DragValue, text};
use slint::{ComponentHandle as _, Model as _};

/// Crown Main selected, the Upper Girdle following it, the angle handle pressed.
fn pressed_on_a_followed_tier() -> Stage {
    let stage = Stage::new("Diamond");
    stage
        .ctx
        .state
        .borrow_mut()
        .set_tier_relation(3, "[Crown Main] + 6.5")
        .expect("the Upper Girdle follows Crown Main");
    stage.select(2);
    stage.land();
    let (tip, _) = stage.angle_pull(0.0);
    stage
        .ui
        .global::<ManipulateModel>()
        .invoke_drag_begin(0, tip.0, tip.1);
    stage
}

/// Moves the pointer `travel` px along the handle and lets the queue apply it.
fn drag_to(stage: &Stage, travel: f32) {
    let (_, (x, y)) = stage.angle_pull(travel);
    stage
        .ui
        .global::<ManipulateModel>()
        .invoke_drag_move(x, y, false);
    pump(16);
}

/// The messages on screen, newest first, as (kind, text).
fn messages(stage: &Stage) -> Vec<(String, String)> {
    stage
        .ui
        .global::<MessageModel>()
        .get_rows()
        .iter()
        .map(|row| (row.kind.to_string(), row.text.to_string()))
        .collect()
}

#[test]
fn a_refused_value_is_told_once_at_the_release() {
    on_ui_thread(|| {
        let stage = pressed_on_a_followed_tier();
        let model = stage.ui.global::<ManipulateModel>();
        let hint = || model.get_hint_text().to_string();
        drag_to(&stage, 20.0);
        stage.land();
        let noted = hint();
        assert!(messages(&stage).is_empty(), "{:?}", messages(&stage));
        let mut refused = Vec::new();
        for travel in [350.0, 368.0] {
            drag_to(&stage, travel);
            let shown = hint();
            assert!(shown.starts_with("Crown Main -> "), "{shown}");
            assert!(shown.contains("Upper Girdle would come out at"), "{shown}");
            assert!(messages(&stage).is_empty(), "{:?}", messages(&stage));
            refused.push(shown);
        }
        assert_ne!(refused[0], refused[1]);
        drag_to(&stage, 20.0);
        assert_eq!(hint(), noted);
        assert!(messages(&stage).is_empty(), "{:?}", messages(&stage));
        drag_to(&stage, 350.0);
        model.invoke_drag_end();
        let told = messages(&stage);
        assert_eq!(told.len(), 2, "{told:?}");
        assert_eq!(told[0].0, "info");
        assert!(told[0].1.starts_with("Set Crown Main to"), "{told:?}");
        assert_eq!(told[1].0, "error");
        assert!(told[1].1.contains("Upper Girdle would come out at"), "{told:?}");
    });
    on_ui_thread(|| {
        let stage = pressed_on_a_followed_tier();
        drag_to(&stage, 20.0);
        stage.land();
        drag_to(&stage, 350.0);
        stage.ui.global::<ManipulateModel>().invoke_drag_cancel();
        assert_eq!(
            messages(&stage),
            [("info".to_owned(), text::DRAG_CANCELLED_TOAST.to_owned())]
        );
    });
}

/// Ending, cancelling or beginning a drag discards the queued 16 ms
/// intent through the same method, so it cannot reach the next gesture.
#[test]
fn discarding_the_queue_drops_the_pending_intent() {
    let queue = EditIntentQueue::new(|_intent| {});
    queue.post(EditIntent::DragTier {
        tier: 2,
        value: DragValue::Mast(1.0),
    });
    assert!(queue.has_pending());
    queue.discard_pending();
    assert!(!queue.has_pending());
}
