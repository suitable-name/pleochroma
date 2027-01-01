//! The note and the cheater offset of one tier: the stored text a field shows, and the commit of
//! a typed one. A tier is named by its form identity, so the selection plays no part.
//!
//! A note is finish-only and keeps the solved masts; a cheater offset turns the index positions
//! the solver reads, so it can move masts and needs the replan.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_cut_core::Edit;
use pleochroma_editor::loading::{NumberExprError, eval_number};
use slint::{ComponentHandle, Model, SharedString};

use super::{
    design_forms::{EditHandles, apply_and_refresh},
    nudge::TIER_GONE_TEXT,
};
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{BUSY_EDIT_TEXT, state::EditorState, view::SolidLastSolved},
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// A typed text, read.
enum TypedAnnotation {
    /// `None` clears the note.
    Note(Option<String>),
    /// `None` clears the offset.
    Cheater(Option<f64>),
}

/// Wires the two annotations of a tier: the stored text and the commit of each.
pub(in crate::gui::editor) fn setup_tier_annotation_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let handles = EditHandles {
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
    };
    let model = ui.global::<EditorModel>();
    let weak = ui.as_weak();
    model.on_saved_tier_annotation(move |identity, cheater, _revision| {
        weak.upgrade()
            .map_or_else(SharedString::new, |ui| saved_text(&ui, &identity, cheater))
    });
    let (note_state, note_handles, weak) = (Rc::clone(state), handles.clone(), ui.as_weak());
    model.on_commit_tier_note(move |identity, text| {
        weak.upgrade().map_or_else(SharedString::new, |ui| {
            commit_annotation(&ui, &note_state, &note_handles, &identity, &text, false)
        })
    });
    let (state, weak) = (Rc::clone(state), ui.as_weak());
    model.on_commit_tier_cheater(move |identity, text| {
        weak.upgrade().map_or_else(SharedString::new, |ui| {
            commit_annotation(&ui, &state, &handles, &identity, &text, true)
        })
    });
}

/// The text the design holds for the tier with `identity`, from the lists pushed with the
/// identities; "" for a tier that is not there. It reads no editor state, so a binding may ask at
/// any moment.
fn saved_text(ui: &MainWindow, identity: &str, cheater: bool) -> SharedString {
    if identity.is_empty() {
        return SharedString::new();
    }
    let model = ui.global::<EditorModel>();
    let Some(row) = model
        .get_tier_form_identities()
        .iter()
        .position(|held| held == identity)
    else {
        return SharedString::new();
    };
    let texts = if cheater {
        model.get_tier_cheater_texts()
    } else {
        model.get_tier_note_texts()
    };
    texts.row_data(row).unwrap_or_default()
}

/// The cheater-offset field: blank clears the offset (`Ok(None)`), otherwise a number or
/// arithmetic (`12 + 0.5`). `Err` is the sentence why not; a value that is not finite reads "...
/// is not a number." like any other text that is no number.
fn cheater_offset_from_text(text: &str) -> Result<Option<f64>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    match eval_number(trimmed, None) {
        Ok(value) if value.is_finite() => Ok(Some(value)),
        Ok(_) => Err(NumberExprError::NotANumber.message("Cheater offset", trimmed)),
        Err(error) => Err(error.message("Cheater offset", trimmed)),
    }
}

/// The edit that gives the tier with `identity` the typed value, with its row; `None` when the
/// design holds that value already. `Err` when the tier is gone.
fn annotation_edit(
    st: &EditorState,
    identity: &str,
    typed: TypedAnnotation,
) -> Result<Option<(usize, Edit)>, String> {
    let row = st
        .row_of_tier_identity(identity)
        .ok_or_else(|| TIER_GONE_TEXT.to_owned())?;
    Ok(match typed {
        TypedAnnotation::Note(note) => (st.design.tier_note(row) != note.as_deref())
            .then_some((row, Edit::SetTierNote { index: row, note })),
        TypedAnnotation::Cheater(offset_deg) => (st
            .design
            .cheater_offset_deg(row)
            .map(f64::to_bits)
            != offset_deg.map(f64::to_bits))
        .then_some((
            row,
            Edit::SetCheaterOffset {
                index: row,
                offset_deg,
            },
        )),
    })
}

/// The commit of a typed note, or with `cheater` of a typed offset: "" when it is applied or
/// unchanged, else the sentence that says why not. It shows no message.
fn commit_annotation(
    ui: &MainWindow,
    state: &RefCell<EditorState>,
    handles: &EditHandles,
    identity: &str,
    text: &str,
    cheater: bool,
) -> SharedString {
    if !crate::gui::editor::drain_queued_edits(ui) {
        return BUSY_EDIT_TEXT.into();
    }
    let typed = if cheater {
        match cheater_offset_from_text(text) {
            Ok(offset) => TypedAnnotation::Cheater(offset),
            Err(sentence) => return sentence.into(),
        }
    } else {
        TypedAnnotation::Note((!text.trim().is_empty()).then(|| text.to_owned()))
    };
    let Ok(mut st) = state.try_borrow_mut() else {
        return BUSY_EDIT_TEXT.into();
    };
    let (row, edit) = match annotation_edit(&st, identity, typed) {
        Ok(Some(found)) => found,
        Ok(None) => return SharedString::new(),
        Err(sentence) => return sentence.into(),
    };
    let dirty = BTreeSet::from([row]);
    match apply_and_refresh(ui, handles, &mut st, edit, &dirty) {
        Ok(()) => SharedString::new(),
        Err(sentence) => sentence.into(),
    }
}

#[cfg(test)]
mod tests {
    use pleochroma_cut_ui_units::on_ui_thread;

    use super::*;
    use crate::gui::editor::{
        callbacks::test_window::{TestWindow, round_brilliant},
        view::refresh_editor_panel_stale,
    };

    fn editor() -> RefCell<EditorState> {
        use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
        let mut editor = EditorState::fresh();
        editor.design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        RefCell::new(editor)
    }

    #[test]
    fn a_typed_annotation_goes_to_the_tier_it_was_typed_for() {
        let mut st = editor().into_inner();
        let identity = st.tier_form_identity(0);
        st.apply(Edit::MoveTier { from: 0, to: 1 })
            .expect("the move applies");
        let note = |text: Option<&str>| TypedAnnotation::Note(text.map(str::to_owned));
        let note_edit = |index, note: Option<&str>| {
            Ok(Some((
                index,
                Edit::SetTierNote {
                    index,
                    note: note.map(str::to_owned),
                },
            )))
        };
        let offset_edit = |offset_deg| {
            Ok(Some((
                1,
                Edit::SetCheaterOffset {
                    index: 1,
                    offset_deg,
                },
            )))
        };

        assert_eq!(annotation_edit(&st, &identity, note(None)), Ok(None));
        let typed = note(Some("check meet here"));
        let wanted = note_edit(1, Some("check meet here"));
        assert_eq!(annotation_edit(&st, &identity, typed), wanted);
        st.apply(Edit::SetTierNote {
            index: 1,
            note: Some("check meet here".to_owned()),
        })
        .expect("the note applies");
        let typed = note(Some("check meet here"));
        assert_eq!(annotation_edit(&st, &identity, typed), Ok(None));
        let cleared = note_edit(1, None);
        assert_eq!(annotation_edit(&st, &identity, note(None)), cleared);

        let half = TypedAnnotation::Cheater(Some(0.5));
        assert_eq!(annotation_edit(&st, &identity, half), offset_edit(Some(0.5)));
        st.apply(Edit::SetCheaterOffset {
            index: 1,
            offset_deg: Some(0.5),
        })
        .expect("the offset applies");
        let half = TypedAnnotation::Cheater(Some(0.5));
        assert_eq!(annotation_edit(&st, &identity, half), Ok(None));
        st.apply(Edit::SetCheaterOffset {
            index: 1,
            offset_deg: Some(0.0),
        })
        .expect("the offset applies");
        let signed = TypedAnnotation::Cheater(Some(-0.0));
        assert_eq!(
            annotation_edit(&st, &identity, signed),
            offset_edit(Some(-0.0))
        );

        let removed = st.tier_form_identity(3);
        st.apply(Edit::RemoveTier { index: 3 })
            .expect("the removal applies");
        for gone in [removed.as_str(), "", "7:concave:3"] {
            assert_eq!(
                annotation_edit(&st, gone, note(Some("x"))),
                Err(TIER_GONE_TEXT.to_owned()),
                "{gone:?}"
            );
        }
    }

    #[test]
    fn a_commit_answers_in_one_sentence_and_shows_no_message() {
        on_ui_thread(|| {
            let w = TestWindow::on(round_brilliant());
            setup_tier_annotation_callbacks(
                &w.ui,
                &w.state,
                &w.render_ctx,
                &w.preview_state,
                &w.solid_last_solved,
            );
            let model = w.ui.global::<EditorModel>();
            model.set_selected_tier_index(2);
            refresh_editor_panel_stale(&w.ui, &w.render_ctx, &w.state.borrow(), &BTreeSet::new());
            let id = SharedString::from(w.state.borrow().tier_form_identity(0));
            let note = |text: &str| model.invoke_commit_tier_note(id.clone(), text.into());
            let cheater = |text: &str| model.invoke_commit_tier_cheater(id.clone(), text.into());
            let read = |identity: &str| {
                let saved = |cheater| {
                    model.invoke_saved_tier_annotation(identity.into(), cheater, "".into())
                };
                (saved(false).to_string(), saved(true).to_string())
            };
            let shows = |note: &str, offset: &str| {
                assert_eq!(read(&id), (note.to_owned(), offset.to_owned()));
            };
            let stored_note = || w.state.borrow().design.tier_note(0).map(str::to_owned);
            let stored_offset = || w.state.borrow().design.cheater_offset_deg(0);

            assert_eq!(note("check meet here"), "");
            assert_eq!(note("check meet here"), "");
            assert_eq!(stored_note().as_deref(), Some("check meet here"));
            shows("check meet here", "");

            assert_eq!(note("   "), "");
            assert_eq!(stored_note(), None);
            shows("", "");

            assert_eq!(cheater("12 + 0.5"), "");
            assert_eq!(cheater("12.50"), "");
            assert_eq!(stored_offset(), Some(12.5));
            shows("", "12.5");

            assert_eq!(cheater("abc"), "Cheater offset 'abc' is not a number.");
            assert_eq!(stored_offset(), Some(12.5));
            shows("", "12.5");

            assert_eq!(cheater(""), "");
            assert_eq!(stored_offset(), None);
            shows("", "");

            let gone = SharedString::from("gone");
            assert_eq!(
                model.invoke_commit_tier_note(gone.clone(), "x".into()),
                TIER_GONE_TEXT
            );
            assert_eq!(
                model.invoke_commit_tier_cheater(gone, "1".into()),
                TIER_GONE_TEXT
            );
            {
                let _held = w.state.borrow_mut();
                assert_eq!(note("y"), BUSY_EDIT_TEXT);
            }
            model.on_flush_pending_nudges(|| true);
            assert_eq!(note("y"), BUSY_EDIT_TEXT);

            shows("", "");
            assert_eq!(read("gone"), (String::new(), String::new()));
            assert_eq!(read(""), (String::new(), String::new()));
            assert_eq!(w.message().0, "");
            let state = w.state.borrow();
            assert_eq!(state.design.tier_note(2), None);
            assert_eq!(state.design.cheater_offset_deg(2), None);
            assert_eq!(state.history().len_undo(), 4);
            drop(state);
            crate::gui::window_local::release_all();
        });
    }

    /// A note is a finish-only edit and applying it runs no solve. A cheater offset is not: it
    /// turns the tier's index positions the solver reads, so it can move masts
    /// (`Edit::keeps_masts`).
    #[test]
    fn applying_a_note_runs_no_solve_and_a_cheater_offset_is_a_mast_edit() {
        use pleochroma_cut_core::Design;
        let editor = editor();
        let note = Edit::SetTierNote {
            index: 0,
            note: Some("n".to_owned()),
        };
        let cheater = Edit::SetCheaterOffset {
            index: 0,
            offset_deg: Some(1.5),
        };
        assert!(note.keeps_masts(), "the finish-only branch is taken");
        assert!(!cheater.keeps_masts(), "a cheater offset can move masts");
        let before = Design::solve_call_count();
        let mut state = editor.borrow_mut();
        state.apply(note).expect("the note applies");
        assert_eq!(Design::solve_call_count(), before, "no solve for a note");
        state.apply(cheater).expect("the offset applies");
    }

    #[test]
    fn a_blank_cheater_offset_clears_it() {
        assert_eq!(cheater_offset_from_text(""), Ok(None));
        assert_eq!(cheater_offset_from_text("   "), Ok(None));
    }

    #[test]
    fn a_cheater_offset_is_a_number_or_a_sentence_with_the_field_name() {
        assert_eq!(cheater_offset_from_text("12 + 0.5"), Ok(Some(12.5)));
        assert_eq!(cheater_offset_from_text("3"), Ok(Some(3.0)));
        for text in ["abc", "inf"] {
            assert_eq!(
                cheater_offset_from_text(text),
                Err(format!("Cheater offset '{text}' is not a number."))
            );
        }
        let message = cheater_offset_from_text("(2 + 3").unwrap_err();
        assert!(
            message.starts_with("Cheater offset '(2 + 3' cannot be calculated:"),
            "{message}"
        );
    }
}
