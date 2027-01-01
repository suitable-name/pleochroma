//! The question an export asks about what its format cannot hold. The export of the editor and
//! the export of the library both ask it here, so the two word the same loss the same way.

use super::super::confirm::ask_write_confirm;
use crate::MainWindow;

/// The confirm dialog's title and paragraph for what an export loses: the concave tiers,
/// the frosting, or both. `None` when nothing is lost.
#[must_use]
pub(in crate::gui) fn loss_notice(
    concave: Option<String>,
    frosting: Option<String>,
) -> Option<(&'static str, String)> {
    match (concave, frosting) {
        (None, None) => None,
        (Some(concave), None) => Some(("Concave Tiers Are Not Part of This Format", concave)),
        (None, Some(frosting)) => Some(("Frosting Is Not Part of This Format", frosting)),
        (Some(concave), Some(frosting)) => Some((
            "Some Content Is Not Part of This Format",
            format!("{concave}\n{frosting}"),
        )),
    }
}

/// Runs `proceed` at once when nothing is lost. Otherwise it runs after the cutter accepts
/// the loss in `notice` (see [`loss_notice`]). This happens before any picker opens, so
/// declining writes nothing.
pub(in crate::gui) fn confirm_loss_then(
    ui: &MainWindow,
    notice: Option<(&'static str, String)>,
    proceed: impl FnOnce(&MainWindow) + 'static,
) {
    match notice {
        None => proceed(ui),
        Some((title, notice)) => ask_write_confirm(
            ui,
            title,
            format!("{notice}\n\nExport anyway?"),
            "Export Anyway",
            None,
            proceed,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{confirm_loss_then, loss_notice};
    use crate::{EditorModel, MainWindow, gui::editor::native_io::setup_write_confirm_dialog_callbacks};
    use pleochroma_cut_test_support::app_source::production_sources;
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle;
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn the_three_titles_follow_what_is_lost() {
        let text = |text: &str| Some(text.to_owned());
        assert_eq!(loss_notice(None, None), None);
        for (concave, frosting, title, paragraph) in [
            (text("c"), None, "Concave Tiers Are Not Part of This Format", "c"),
            (None, text("f"), "Frosting Is Not Part of This Format", "f"),
            (
                text("c"),
                text("f"),
                "Some Content Is Not Part of This Format",
                "c\nf",
            ),
        ] {
            assert_eq!(
                loss_notice(concave, frosting),
                Some((title, paragraph.to_owned()))
            );
        }
    }

    #[test]
    fn nothing_lost_goes_on_and_a_loss_asks_first() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            setup_write_confirm_dialog_callbacks(&ui);
            let editor = ui.global::<EditorModel>();
            let went = Rc::new(Cell::new(0));
            let ask = |notice: Option<(&'static str, String)>| {
                let went = Rc::clone(&went);
                confirm_loss_then(&ui, notice, move |_| went.set(went.get() + 1));
            };
            let frosting = || Some(("Frosting Is Not Part of This Format", "f".to_owned()));

            ask(None);
            assert_eq!(went.get(), 1);
            assert!(!editor.get_write_confirm_open());

            ask(frosting());
            assert_eq!(went.get(), 1);
            assert!(editor.get_write_confirm_open());
            assert_eq!(
                editor.get_write_confirm_heading(),
                "Frosting Is Not Part of This Format"
            );
            assert_eq!(editor.get_write_confirm_message(), "f\n\nExport anyway?");
            assert_eq!(editor.get_write_confirm_primary_label(), "Export Anyway");
            editor.invoke_write_confirm_accept();
            assert_eq!(went.get(), 2);

            ask(frosting());
            editor.invoke_write_confirm_cancel();
            assert_eq!(went.get(), 2);
            assert!(!editor.get_write_confirm_open());
        });
    }

    #[test]
    fn each_shared_rule_stands_once() {
        let (mut titles, mut sentences, mut old_names, mut indexes, mut all_shapes) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for file in production_sources() {
            let path = file.path().to_owned();
            let code = file.code();
            let literals: Vec<String> = file
                .literals()
                .into_iter()
                .map(|literal| literal.text)
                .collect();
            let said = |wanted: &str| literals.iter().any(|text| text.contains(wanted));
            if said("Frosting Is Not Part of This Format") {
                titles.push(path.clone());
            }
            if said("has no notation for frosting") {
                sentences.push(path.clone());
            }
            if code.contains("RECONSTRUCT_FALLBACK_INDEX")
                || code.contains("PLACEHOLDER_REFRACTIVE_INDEX")
            {
                old_names.push(path.clone());
            }
            if (path.starts_with("src/gui/library") || path.starts_with("src/gui/editor/loading"))
                && code.contains("1.54")
            {
                indexes.push(path.clone());
            }
            if path.starts_with("src/gui/library/search") && said("All Shapes") {
                all_shapes.push(path);
            }
        }
        assert_eq!(titles, ["src/gui/editor/native_io/export/loss.rs"]);
        assert!(sentences.is_empty(), "{sentences:?}");
        assert!(old_names.is_empty(), "{old_names:?}");
        assert!(indexes.is_empty(), "{indexes:?}");
        assert_eq!(all_shapes, ["src/gui/library/search/filters.rs"]);
    }
}
