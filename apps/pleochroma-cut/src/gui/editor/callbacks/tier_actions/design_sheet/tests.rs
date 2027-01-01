//! The commits of the design's details.

use std::{cell::RefCell, rc::Rc};

use pleochroma_cut_core::{Design, Edit};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::index_offset::INDEX_OFFSET_ERROR;
use slint::ComponentHandle;

use super::{
    BUSY_EDIT_TEXT, DetailsPart, dropped_sentence, edited_headers, edited_lines,
    setup_design_sheet_callbacks, typed_details_edit,
};
use crate::{
    DesignSheetModel, EditorModel,
    gui::editor::{callbacks::test_window::TestWindow, state::EditorState},
};

fn lines(list: &[&str]) -> Vec<String> {
    list.iter().map(|line| (*line).to_owned()).collect()
}

fn texts(headers: &[&str], footnotes: &[&str]) -> Edit {
    Edit::SetDesignText {
        headers: lines(headers),
        footnotes: lines(footnotes),
    }
}

/// A design with a title, one further header line, one footnote and an offset of 3 teeth.
fn detailed() -> Design {
    let mut design = EditorState::fresh().design.clone();
    design.meta.headers = lines(&["Old", "By A. Cutter"]);
    design.meta.footnotes = lines(&["Girdle 2 %"]);
    design.meta.gear_index_offset = 3.0;
    design
}

#[test]
fn a_typed_gear_or_order_that_was_not_used_is_named() {
    const GEAR: &str =
        "The typed gear (100 teeth) was not applied. Use Change Gear... in the Design sheet.";
    const ORDER: &str =
        "The typed symmetry (5-fold) was not applied. Use Apply Symmetry in the Design sheet.";

    assert_eq!(dropped_sentence("", ""), None);
    assert_eq!(dropped_sentence("100", "").as_deref(), Some(GEAR));
    assert_eq!(dropped_sentence("", "5").as_deref(), Some(ORDER));
    assert_eq!(dropped_sentence("100", "5"), Some(format!("{GEAR} {ORDER}")));

    on_ui_thread(|| {
        let w = TestWindow::on(EditorState::fresh().design.clone());
        setup_design_sheet_callbacks(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let sheet = w.ui.global::<DesignSheetModel>();
        sheet.invoke_proposals_dropped("".into(), "".into());
        assert_eq!(w.message().0, "");
        sheet.invoke_proposals_dropped("100".into(), "".into());
        assert_eq!(w.message(), (GEAR.to_owned(), "info".to_owned()));
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_typed_detail_changes_its_own_part_only() {
    let design = detailed();
    let edit = |part, text| typed_details_edit(&design, part, text);
    let kept = ["Girdle 2 %"];

    assert_eq!(
        edit(DetailsPart::Title, "New name"),
        Ok(Some(texts(&["New name", "By A. Cutter"], &kept)))
    );
    assert_eq!(edit(DetailsPart::Title, "Old"), Ok(None));
    assert_eq!(
        edit(DetailsPart::Title, ""),
        Ok(Some(texts(&["", "By A. Cutter"], &kept)))
    );
    assert_eq!(
        edit(DetailsPart::Headers, "X\n\nY"),
        Ok(Some(texts(&["Old", "X", "", "Y"], &kept)))
    );
    assert_eq!(
        edit(DetailsPart::Headers, ""),
        Ok(Some(texts(&["Old"], &kept)))
    );
    assert_eq!(
        edit(DetailsPart::Footnotes, ""),
        Ok(Some(texts(&["Old", "By A. Cutter"], &[])))
    );
    assert_eq!(edit(DetailsPart::Footnotes, "Girdle 2 %"), Ok(None));
    assert_eq!(
        edit(DetailsPart::IndexOffset, "1.5"),
        Ok(Some(Edit::SetGearIndexOffset { teeth: 1.5 }))
    );
    assert_eq!(edit(DetailsPart::IndexOffset, "1.5 + 1.5"), Ok(None));
    for text in ["", "abc"] {
        assert_eq!(
            edit(DetailsPart::IndexOffset, text),
            Err(INDEX_OFFSET_ERROR.to_owned()),
            "{text:?}"
        );
    }
}

#[test]
fn untouched_text_keeps_the_lines_and_a_changed_one_keeps_the_marker_first() {
    const MARKER: &str = "RECONSTRUCTED -- mast distances are solved, not original -- x";
    let stored = lines(&[MARKER, "T", "x"]);
    let extra = format!("{MARKER}\nx");
    assert_eq!(edited_headers(&stored, "T", &extra), stored);
    assert_eq!(
        edited_headers(&stored, "New", &extra),
        lines(&[MARKER, "New", "x"])
    );
    // The cutter deleted the marker.
    assert_eq!(edited_headers(&stored, "T", "x"), lines(&["T", "x"]));
    let behind = lines(&["T", MARKER]);
    assert_eq!(edited_headers(&behind, "T", MARKER), behind);
}

#[test]
fn changing_gear_offset_can_keep_literal_semicolons_and_blank_lines() {
    let headers = lines(&["A; B", "", "Line; two"]);
    let feet = lines(&["", "Foot; note", ""]);
    let extra = headers[1..].join("\n");
    assert_eq!(edited_headers(&headers, &headers[0], &extra), headers);
    assert_eq!(edited_lines(&feet, &feet.join("\n")), feet);
    assert_eq!(
        edited_lines(&feet, "Changed; value\n\nLast"),
        ["Changed; value", "", "Last"]
    );
}

#[test]
fn the_commit_of_a_detail_answers_busy_refused_unchanged_and_applied() {
    on_ui_thread(|| {
        let w = TestWindow::on(EditorState::fresh().design.clone());
        setup_design_sheet_callbacks(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let state: Rc<RefCell<EditorState>> = Rc::clone(&w.state);
        let editor = w.ui.global::<EditorModel>();
        let steps = || state.borrow().history().len_undo();
        let title = |text: &str| editor.invoke_commit_design_title(text.into()).to_string();

        {
            let held = state.borrow_mut();
            assert_eq!(title("X"), BUSY_EDIT_TEXT);
            drop(held);
        }
        editor.on_flush_pending_nudges(|| true);
        assert_eq!(title("X"), BUSY_EDIT_TEXT);
        editor.on_flush_pending_nudges(|| false);
        assert_eq!(steps(), 0);

        let refused = editor.invoke_commit_index_offset("".into());
        assert_eq!(refused.as_str(), INDEX_OFFSET_ERROR);
        assert_eq!(state.borrow().design.meta.gear_index_offset.to_bits(), 0);
        assert_eq!(steps(), 0);

        assert_eq!(title(""), "");
        assert_eq!(steps(), 0);

        assert_eq!(title("New name"), "");
        assert_eq!(
            state.borrow().design.meta.headers.first().map(String::as_str),
            Some("New name")
        );
        assert_eq!(editor.get_design_title().as_str(), "New name");
        assert!(state.borrow_mut().undo().expect("the undo replays").is_some());
        assert_eq!(state.borrow().design.meta.headers, [] as [String; 0]);

        let headers = editor.invoke_commit_design_headers("By A. Cutter".into());
        assert_eq!(headers.as_str(), "");
        let footnotes = editor.invoke_commit_design_footnotes("Test cut".into());
        assert_eq!(footnotes.as_str(), "");
        assert_eq!(state.borrow().design.meta.headers, lines(&["", "By A. Cutter"]));
        assert_eq!(state.borrow().design.meta.footnotes, lines(&["Test cut"]));
        assert_eq!(w.planned_generation(), 0, "a text asks for no new picture");

        let before = steps();
        let offset = editor.invoke_commit_index_offset("2".into());
        assert_eq!(offset.as_str(), "");
        assert_eq!(
            state.borrow().design.meta.gear_index_offset.to_bits(),
            2.0_f64.to_bits()
        );
        assert_eq!(steps(), before + 1);
        assert_eq!(w.planned_generation(), state.borrow().current_generation());
        assert_eq!(w.message().0, "");
        crate::gui::window_local::release_all();
    });
}
