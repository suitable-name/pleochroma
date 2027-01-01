//! The sentences of a load from the design library.

use std::borrow::Cow;

/// Load Selected without a selected design.
pub(super) const NOTHING_SELECTED: &str = "No design is selected in the library.";
/// Load Selected while the record of the selected design is still on its way.
pub(super) const STILL_READING: &str =
    "The selected design is still being read. Try again in a moment.";
/// The open design gained edits while the other one was read.
pub(super) const EDITED_WHILE_LOADING: &str = "The design was edited while the library design \
     was loading. Loading it will discard those unsaved changes.";
/// The row is not the one the window shows any more.
pub(super) const ROW_CHANGED: &str = "The library design changed. Select it again, then load it.";
/// The row was written between the first and the last look of the read.
pub(super) const CHANGED_WHILE_LOADING: &str =
    "The design changed while it was loading. Select it again, then load it.";
/// The row was deleted.
pub(super) const ROW_GONE: &str = "This design is no longer in the library.";
/// The selection moved while the unsaved-changes question was open.
pub(super) const SELECTION_CHANGED: &str =
    "The library selection changed. Choose Load Selected again.";
/// No library was opened for this window.
pub(super) const NO_LIBRARY: &str = "The library is not open yet.";

/// What Load Selected says without a committed design, from the entry id the library has asked
/// for (negative for none).
#[must_use]
pub(super) const fn no_target_text(requested: i32) -> &'static str {
    if requested >= 0 {
        STILL_READING
    } else {
        NOTHING_SELECTED
    }
}

/// `text` closed with a full stop, for sentences that come from the database or a parser. A text
/// that ends a sentence already, and an empty one, stay as they are.
#[must_use]
pub(super) fn with_full_stop(text: &str) -> Cow<'_, str> {
    if text.is_empty() || text.ends_with(['.', '!', '?']) {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(format!("{text}."))
    }
}

#[cfg(test)]
mod tests {
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle;

    use super::super::report_load_failure;
    use super::{
        CHANGED_WHILE_LOADING, EDITED_WHILE_LOADING, NO_LIBRARY, NOTHING_SELECTED, ROW_CHANGED, ROW_GONE, SELECTION_CHANGED, STILL_READING,
        no_target_text, with_full_stop,
    };
    use crate::{
        LibraryModel, ViewportModel,
        gui::editor::{
            callbacks::test_window::{TestWindow, round_brilliant},
            landing::Landing,
        },
    };

    #[test]
    fn the_messages_of_a_load_are_sentences_about_designs() {
        let texts = [
            NOTHING_SELECTED,
            STILL_READING,
            EDITED_WHILE_LOADING,
            ROW_CHANGED,
            CHANGED_WHILE_LOADING,
            ROW_GONE,
            SELECTION_CHANGED,
            NO_LIBRARY,
        ];
        for text in texts {
            assert!(text.ends_with('.') && !text.ends_with(".."), "{text}");
            let lower = text.to_lowercase();
            for word in ["diagram", "catalog", "--", "entry"] {
                assert!(!lower.contains(word), "{text}: {word}");
            }
        }
        let stops = [("x", "x."), ("x.", "x."), ("x!", "x!"), ("x?", "x?"), ("", "")];
        for (text, expected) in stops {
            assert_eq!(with_full_stop(text), expected, "{text:?}");
        }

        on_ui_thread(|| {
            let window = TestWindow::on(round_brilliant());
            report_load_failure(&window.ui, "Row gone", 7, Landing::ShowEditView);
            assert_eq!(window.message(), ("Row gone.".to_owned(), "error".to_owned()));

            let window = TestWindow::on(round_brilliant());
            let library = window.ui.global::<LibraryModel>();
            let viewport = window.ui.global::<ViewportModel>();
            library.set_selected_entry_id(8);
            report_load_failure(&window.ui, "Row gone", 7, Landing::FromSelection);
            assert_eq!(viewport.get_view_only_reason(), 0);

            library.set_selected_entry_id(7);
            report_load_failure(&window.ui, "Row gone", 7, Landing::FromSelection);
            assert_eq!(viewport.get_view_only_reason(), 3);
            assert_eq!(viewport.get_view_only_text().as_str(), "Row gone.");
            assert_eq!(window.message().0, "");
        });
    }

    #[test]
    fn load_selected_says_whether_a_design_is_selected() {
        assert_eq!(no_target_text(-1), NOTHING_SELECTED);
        assert_eq!(no_target_text(0), STILL_READING);
        assert_eq!(no_target_text(7), STILL_READING);
    }

    #[test]
    fn the_manual_quotes_the_messages_of_a_load() {
        let chapter = pleochroma_rules::flat(include_str!(
            "../../../../../../docs/manual/03-loading-and-tier-list.md"
        ));
        assert!(chapter.contains(NOTHING_SELECTED));
        let sentence = crate::gui::editor::loading::RecoveryNotice::AngleTable.sentence();
        assert!(chapter.contains(&sentence));
        assert!(!chapter.contains("No diagram selected to load"));
    }
}
