//! Emptying a surface and pushing the metrics strip into its Slint model.

use super::{CompareMetricRow, CompareModel, StripText, SurfaceHandle};
use pleochroma_editor::compare_view::session::KEEP_WAITS;
use slint::{Image, ModelRc, SharedString, VecModel};

/// Empties `handle`'s surface: no session, no images, no optical figures, `status` on the
/// status line.
pub(in crate::gui::editor::compare) fn reset_surface(handle: &SurfaceHandle, status: &str) {
    handle.with_model(|model| {
        model.set_is_open(false);
        model.set_optimizer_inline_open(false);
        model.set_after_waiting(false);
        model.set_before_unavailable(false);
        push_keep_problem(&model, Some(KEEP_WAITS));
        model.set_before_image(Image::default());
        model.set_after_image(Image::default());
        model.set_overlay_image(Image::default());
        model.set_status(status.into());
        clear_strip(&model);
    });
}

/// Shows why the change cannot be applied; `None` when it can.
pub(in crate::gui::editor::compare) fn push_keep_problem(
    model: &CompareModel<'_>,
    problem: Option<&str>,
) {
    model.set_keep_problem(problem.unwrap_or_default().into());
}

/// Pushes `strip` into the metrics strip's properties of `model`.
pub(super) fn push_strip(model: &CompareModel<'_>, strip: &StripText) {
    let rows: Vec<CompareMetricRow> = strip
        .rows
        .iter()
        .map(|row| CompareMetricRow {
            label: row.label.into(),
            before: row.before.as_str().into(),
            after: row.after.as_str().into(),
            change: row.change.as_str().into(),
            verdict: row.tone.word().into(),
            tone: row.tone.code(),
        })
        .collect();
    model.set_metric_rows(ModelRc::new(VecModel::from(rows)));
    let zones = strip.zones.as_ref();
    model.set_has_aset(zones.is_some());
    model.set_aset_before(ModelRc::new(VecModel::from(
        zones.map_or_else(Vec::new, |zones| zones.before.to_vec()),
    )));
    model.set_aset_after(ModelRc::new(VecModel::from(
        zones.map_or_else(Vec::new, |zones| zones.after.to_vec()),
    )));
    model.set_aset_change(zones.map_or("", |zones| zones.change.as_str()).into());
    model.set_metric_summary(strip.summary.as_str().into());
    model.set_metric_note(strip.note.as_str().into());
    model.set_tilt_available(strip.tilt_available);
    model.set_tilt_running(strip.tilt_running);
    model.set_tilt_done(strip.tilt_done);
    model.set_tilt_progress(strip.tilt_progress);
    model.set_pattern_state(strip.pattern_state);
    model.set_pattern_first_row(strip.pattern_first_row);
    model.set_pattern_row_count(strip.pattern_row_count);
    model.set_pattern_missing(strip.pattern_missing.as_str().into());
    model.set_pattern_missing_hint(strip.pattern_missing_hint.as_str().into());
    model.set_pattern_sentence(strip.pattern_sentence.as_str().into());
}

/// Empties the metrics strip of `model`, the note about what its figures ignore, the four
/// pattern maps and the map pair's segment.
pub(in crate::gui::editor::compare) fn clear_strip(model: &CompareModel<'_>) {
    push_strip(model, &StripText::default());
    model.set_figures_note(SharedString::new());
    model.set_pattern_before_static(Image::default());
    model.set_pattern_after_static(Image::default());
    model.set_pattern_before_reflection(Image::default());
    model.set_pattern_after_reflection(Image::default());
    model.set_pattern_layer(0);
}

#[cfg(test)]
mod tests {
    use super::{
        CompareModel, KEEP_WAITS, StripText, SurfaceHandle, clear_strip, push_keep_problem,
        push_strip, reset_surface,
    };
    use crate::{CompareWindow, MainWindow};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle as _;

    #[test]
    fn the_strip_hands_both_texts_of_the_rate_row_to_the_window() {
        on_ui_thread(|| {
            let window = CompareWindow::new().expect("the compare window builds");
            let model = window.global::<CompareModel>();
            push_strip(
                &model,
                &StripText {
                    pattern_state: 1,
                    pattern_missing: "Pattern: rating failed".into(),
                    pattern_missing_hint: "no thread".into(),
                    ..StripText::default()
                },
            );
            assert_eq!(model.get_pattern_missing(), "Pattern: rating failed");
            assert_eq!(model.get_pattern_missing_hint(), "no thread");
            clear_strip(&model);
            assert_eq!(model.get_pattern_missing(), "");
            assert_eq!(model.get_pattern_missing_hint(), "");
            assert_eq!(model.get_pattern_state(), 0);
        });
    }

    #[test]
    fn the_reason_is_pushed_and_can_keep_follows() {
        on_ui_thread(|| {
            let window = CompareWindow::new().expect("the compare window builds");
            let handle = SurfaceHandle::Window(window.clone_strong());
            let model = window.global::<CompareModel>();
            let read = || (model.get_keep_problem().to_string(), model.get_can_keep());
            let waits = ("Available when both stones are solved.".to_owned(), false);

            push_keep_problem(&model, Some(KEEP_WAITS));
            assert_eq!(read(), waits);
            push_keep_problem(&model, None);
            assert_eq!(read(), (String::new(), true));
            reset_surface(&handle, "Closed");
            assert_eq!(read(), waits);
            assert_eq!(model.get_status(), "Closed");
        });
    }

    fn open(handle: &SurfaceHandle) {
        handle.with_model(|model| {
            model.set_is_open(true);
            model.set_optimizer_inline_open(true);
        });
    }

    fn state(handle: &SurfaceHandle) -> (bool, bool, String) {
        handle.with_model(|model: CompareModel<'_>| {
            (
                model.get_is_open(),
                model.get_optimizer_inline_open(),
                model.get_status().to_string(),
            )
        })
    }

    #[test]
    fn an_emptied_comparison_is_closed() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            let window = CompareWindow::new().expect("the compare window builds");
            let embedded = SurfaceHandle::Embedded(ui);
            let popped = SurfaceHandle::Window(window);
            let emptied = (false, false, "Closed".to_owned());
            for (handle, other) in [(&embedded, &popped), (&popped, &embedded)] {
                open(handle);
                open(other);
                let untouched = state(other);
                reset_surface(handle, "Closed");
                assert_eq!(state(handle), emptied);
                assert_eq!(state(other), untouched);
            }
        });
    }
}
