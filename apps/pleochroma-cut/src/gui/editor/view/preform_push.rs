//! Pushes the design's preform into the Preform tab's fields.
//!
//! A field follows the design unless the cutter typed into it, also while a draft waits for
//! "Apply Preform". The section picture's labels (`PreformDrawingModel`) always show what the
//! design has.

use super::state::{
    EditorState, preform_girdle_label, preform_size_label, preform_y_offset_mm_text,
};
use crate::{EditorModel, MainWindow, PreformDrawingModel};
use pleochroma_cut_core::{PreformShape, PreformSpec};
use pleochroma_editor::loading::preform_source_note;
use slint::{ComponentHandle, SharedString};

/// The text a field shows after the design's value moved from `was` to `now`: a field that still
/// shows `was` was not touched and follows.
fn followed<T: PartialEq + Clone>(field: &T, was: &T, now: &T) -> T {
    if field == was {
        now.clone()
    } else {
        field.clone()
    }
}

/// Lowers the draft flag once nothing differs from the design. A refresh never starts a draft.
fn end_draft_without_difference(model: &EditorModel<'_>) {
    if model.get_preform_edit_pending() {
        model.set_preform_edit_pending(model.invoke_preform_differs());
    }
}

/// Ends the waiting draft when another design was opened.
pub(super) fn sync_preform_edit_epoch(ui: &MainWindow, state: &EditorState) {
    let model = ui.global::<EditorModel>();
    let epoch = state
        .design_epoch
        .load(std::sync::atomic::Ordering::Relaxed)
        .to_string();
    if model.get_preform_edit_epoch().as_str() != epoch {
        model.set_preform_edit_pending(false);
        model.set_preform_y_typed(false);
        model.set_preform_edit_epoch(epoch.into());
    }
}

/// Pushes the shape and the three sizes, and what the design has beside each of them.
pub(super) fn push_preform_shape(ui: &MainWindow, preform: &PreformSpec) {
    let model = ui.global::<EditorModel>();
    let shape = match preform.shape {
        PreformShape::Block => 0,
        PreformShape::Cylinder { .. } => 1,
        PreformShape::Planes(_) => 2,
    };
    let width: SharedString = preform.half_width.to_string().into();
    let ratio: SharedString = preform.length_over_width.to_string().into();
    let depth: SharedString = preform.depth.to_string().into();
    let was_shape = model.get_applied_preform_shape();
    let was_width = model.get_applied_preform_half_width();
    let was_ratio = model.get_applied_preform_ratio();
    let was_depth = model.get_applied_preform_depth();
    model.set_applied_preform_shape(shape);
    model.set_applied_preform_half_width(width.clone());
    model.set_applied_preform_ratio(ratio.clone());
    model.set_applied_preform_depth(depth.clone());
    model.set_preform_source_note(preform_source_note(preform).into());
    let drawing = ui.global::<PreformDrawingModel>();
    drawing.set_half_width(preform_size_label(preform.half_width).into());
    drawing.set_depth(preform_size_label(preform.depth).into());
    if model.get_preform_edit_pending() {
        model.set_preform_shape_index(followed(
            &model.get_preform_shape_index(),
            &was_shape,
            &shape,
        ));
        model.set_preform_half_width(followed(&model.get_preform_half_width(), &was_width, &width));
        model.set_preform_length_over_width(followed(
            &model.get_preform_length_over_width(),
            &was_ratio,
            &ratio,
        ));
        model.set_preform_depth(followed(&model.get_preform_depth(), &was_depth, &depth));
    } else {
        model.set_preform_shape_index(shape);
        model.set_preform_half_width(width);
        model.set_preform_length_over_width(ratio);
        model.set_preform_depth(depth);
    }
    end_draft_without_difference(&model);
}

/// Pushes the girdle offset in millimeters; blank without a scale. A typed offset stays.
pub(in crate::gui::editor) fn push_preform_y_offset(
    ui: &MainWindow,
    offset: f64,
    mm_per_unit: Option<f64>,
) {
    let model = ui.global::<EditorModel>();
    let text = preform_y_offset_mm_text(offset, mm_per_unit);
    model.set_applied_preform_y(text.as_str().into());
    ui.global::<PreformDrawingModel>()
        .set_girdle(preform_girdle_label(offset, mm_per_unit).into());
    if !model.get_preform_y_typed() {
        model.set_preform_y_offset_mm(text.into());
    }
    end_draft_without_difference(&model);
}

#[cfg(test)]
mod tests {
    use pleochroma_cut_ui_units::on_ui_thread;

    use super::*;

    fn spec(half_width: f64, ratio: f64, depth: f64) -> PreformSpec {
        PreformSpec::block(half_width, ratio, depth)
    }

    /// A draft with a typed half-width over a design with an offset of 0.5 mm.
    fn waiting_draft(ui: &MainWindow) {
        let model = ui.global::<EditorModel>();
        model.set_preform_edit_pending(false);
        model.set_preform_y_typed(false);
        push_preform_shape(ui, &spec(1.2, 1.0, 1.3));
        push_preform_y_offset(ui, 0.125, Some(4.0));
        model.set_preform_half_width("1.9".into());
        model.set_preform_edit_pending(true);
    }

    fn offsets(ui: &MainWindow) -> (String, String) {
        let model = ui.global::<EditorModel>();
        (
            model.get_applied_preform_y().to_string(),
            model.get_preform_y_offset_mm().to_string(),
        )
    }

    fn both(mirror: &str, field: &str) -> (String, String) {
        (mirror.to_owned(), field.to_owned())
    }

    #[test]
    fn a_field_follows_only_while_it_was_not_touched() {
        let text = SharedString::from;
        let rows = [("1.2", "1.3"), ("1.9", "1.9"), ("1.3", "1.3"), ("", "")];
        for (field, expected) in rows {
            assert_eq!(
                followed(&text(field), &text("1.2"), &text("1.3")).as_str(),
                expected,
                "{field}"
            );
        }
        assert_eq!(followed(&1, &1, &0), 0);
        assert_eq!(followed(&0, &1, &1), 0);
    }

    #[test]
    fn an_undone_size_leaves_its_field_while_another_waits() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<EditorModel>();
            push_preform_shape(&ui, &spec(1.2, 1.0, 1.3));
            assert_eq!(
                model.get_preform_shape_index(),
                model.get_applied_preform_shape()
            );
            assert_eq!(
                model.get_preform_half_width(),
                model.get_applied_preform_half_width()
            );
            assert_eq!(
                model.get_preform_length_over_width(),
                model.get_applied_preform_ratio()
            );
            assert_eq!(
                model.get_preform_depth(),
                model.get_applied_preform_depth()
            );

            model.set_preform_half_width("1.9".into());
            model.set_preform_edit_pending(true);
            push_preform_shape(&ui, &spec(1.2, 1.0, 1.2));
            assert_eq!(model.get_preform_depth().as_str(), "1.2");
            assert_eq!(model.get_applied_preform_depth().as_str(), "1.2");
            assert_eq!(model.get_preform_half_width().as_str(), "1.9");
            assert!(model.get_preform_edit_pending());

            model.set_preform_half_width("1.2".into());
            push_preform_shape(&ui, &spec(1.2, 1.0, 1.2));
            assert!(!model.get_preform_edit_pending());
        });
    }

    #[test]
    fn an_undone_offset_leaves_the_field_and_a_typed_one_stays() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<EditorModel>();

            waiting_draft(&ui);
            assert_eq!(offsets(&ui), both("0.5", "0.5"));
            push_preform_y_offset(&ui, 0.0, Some(4.0));
            assert_eq!(offsets(&ui), both("0", "0"));

            for typed in ["0.7", ""] {
                waiting_draft(&ui);
                model.set_preform_y_offset_mm(typed.into());
                model.set_preform_y_typed(true);
                push_preform_y_offset(&ui, 0.125, Some(4.0));
                assert_eq!(offsets(&ui), both("0.5", typed));
            }

            waiting_draft(&ui);
            push_preform_y_offset(&ui, 0.125, None);
            assert_eq!(offsets(&ui), both("", ""));
            push_preform_y_offset(&ui, 0.125, Some(4.0));
            assert_eq!(offsets(&ui), both("0.5", "0.5"));
            assert!(model.get_preform_edit_pending());

            waiting_draft(&ui);
            model.set_preform_half_width(model.get_applied_preform_half_width());
            push_preform_y_offset(&ui, 0.125, Some(4.0));
            assert!(!model.get_preform_edit_pending());

            waiting_draft(&ui);
            model.set_preform_edit_pending(false);
            push_preform_y_offset(&ui, 0.125, Some(4.0));
            assert!(!model.get_preform_edit_pending());
        });
    }

    #[test]
    fn the_typed_state_ends_with_the_draft() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<EditorModel>();
            let state = EditorState::fresh();
            state
                .design_epoch
                .store(1, std::sync::atomic::Ordering::Relaxed);
            let wait = || {
                model.set_preform_y_typed(true);
                model.set_preform_edit_pending(true);
            };

            model.set_preform_edit_epoch("0".into());
            wait();
            sync_preform_edit_epoch(&ui, &state);
            assert!(!model.get_preform_y_typed());
            assert!(!model.get_preform_edit_pending());
            assert_eq!(model.get_preform_edit_epoch().as_str(), "1");

            wait();
            sync_preform_edit_epoch(&ui, &state);
            assert!(model.get_preform_y_typed());
            assert!(model.get_preform_edit_pending());
        });
    }

    #[test]
    fn the_preform_push_fills_the_drawing_while_a_draft_waits() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<EditorModel>();
            let drawing = ui.global::<PreformDrawingModel>();
            let labels = || {
                (
                    drawing.get_half_width().to_string(),
                    drawing.get_depth().to_string(),
                    drawing.get_girdle().to_string(),
                )
            };
            let shown = |girdle: &str| ("1.23".to_owned(), "1.5".to_owned(), girdle.to_owned());
            for pending in [false, true] {
                model.set_preform_edit_pending(pending);
                model.set_preform_half_width("1.9".into());
                push_preform_shape(&ui, &spec(1.234_567, 1.0, 1.5));
                push_preform_y_offset(&ui, 0.1, Some(3.0));
                assert_eq!(labels(), shown("0.3 mm"), "pending {pending}");
                if pending {
                    assert_eq!(model.get_preform_half_width().as_str(), "1.9");
                }
                push_preform_y_offset(&ui, 0.1, None);
                assert_eq!(labels(), shown("not known"), "pending {pending}");
            }
        });
    }

    #[test]
    fn both_writers_of_the_offset_use_the_shared_text() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            push_preform_y_offset(&ui, 0.1, Some(3.0));
            assert_eq!(offsets(&ui), both("0.3", "0.3"));
            push_preform_y_offset(&ui, 0.0731, Some(6.37));
            assert_eq!(offsets(&ui), both("0.4656", "0.4656"));
        });
    }
}
