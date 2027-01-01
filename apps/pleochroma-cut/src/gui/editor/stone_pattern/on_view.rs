//! Which design the picture shows: one answer for every window that draws "the design on
//! view".

use std::sync::Mutex;

use pleochroma_cut_core::Design;
use pleochroma_editor::HistoryDesignId;
use pleochroma_vault::db::sqlite::Database;

use super::super::native_io;
use crate::bridge::render_thread::{PlanesOwner, RenderContext};

/// Which design the picture shows. Two equal values are the same design in the same state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::gui) enum StoneOnView {
    /// No design: a render job, the built-in cut, or an editor without one.
    Nothing,
    /// The open design at one place of its history.
    Open(HistoryDesignId),
    /// The Library row with this id.
    Library(i64),
}

/// The design the picture shows. `None`: the editor's state is held by a callback (or there is
/// no editor), so it cannot be told now.
pub(in crate::gui) fn stone_on_view(ctx: &Mutex<RenderContext>) -> Option<StoneOnView> {
    let owner = RenderContext::lock(ctx).planes_owner;
    match owner {
        PlanesOwner::Editor { .. } => native_io::with_live_editor(|state| {
            if state.has_design {
                StoneOnView::Open(state.current_design_id())
            } else {
                StoneOnView::Nothing
            }
        }),
        PlanesOwner::Catalogue { entry_id } => Some(StoneOnView::Library(entry_id)),
        PlanesOwner::Builtin | PlanesOwner::Job { .. } => Some(StoneOnView::Nothing),
    }
}

/// The open design, `None` without a real one.
pub(in crate::gui) fn open_design() -> Option<Design> {
    native_io::live_design()
}

/// The design file of library row `entry_id`; `None` for a row with only an angle table (its
/// depths are placeholders). It reads the library.
pub(in crate::gui) fn library_design(db: &Database, entry_id: i64) -> Option<Design> {
    let full = db.get_diagram_full(entry_id).ok()??;
    let loaded = super::super::loading::design_from_full_record(&full).ok()?;
    (!loaded.used_placeholder).then_some(loaded.design)
}

/// Puts `design` into a live editor of this thread, for tests outside the editor. It ends with
/// the thread of the test.
#[cfg(test)]
pub(in crate::gui) fn show_design_for_test(design: Design) {
    use super::super::state::EditorState;
    use pleochroma_cut_core::History;
    use pleochroma_editor::EditorSession;
    use std::{cell::RefCell, rc::Rc};

    let session = EditorSession::with_history(design, History::new());
    let mut state = EditorState::fresh_from_session(session);
    state.has_design = true;
    native_io::remember_editor_state(&Rc::new(RefCell::new(state)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::batch::test_records::{ASC_TEXT, angle_table_record, store_design_file};
    use crate::gui::editor::{callbacks::test_window::round_brilliant, state::EditorState};
    use pleochroma_cut_core::{Edit, History};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::EditorSession;
    use pleochroma_vault::model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry};
    use std::{cell::RefCell, rc::Rc};

    fn context(owner: PlanesOwner) -> Mutex<RenderContext> {
        Mutex::new(RenderContext {
            planes_owner: owner,
            ..RenderContext::default()
        })
    }

    #[test]
    fn only_a_real_design_is_on_view() {
        on_ui_thread(|| {
            let session = EditorSession::with_history(round_brilliant(), History::new());
            let state = Rc::new(RefCell::new(EditorState::fresh_from_session(session)));
            native_io::remember_editor_state(&state);
            let editor = context(PlanesOwner::Editor { generation: 0 });
            let ask = |owner| stone_on_view(&context(owner));

            state.borrow_mut().has_design = true;
            let id = state.borrow().current_design_id();
            let first = stone_on_view(&editor);
            assert_eq!(first, Some(StoneOnView::Open(id)));
            assert!(open_design().is_some());
            assert_eq!(
                ask(PlanesOwner::Catalogue { entry_id: 7 }), Some(StoneOnView::Library(7))
            );
            assert_eq!(ask(PlanesOwner::Job { job_id: 1 }), Some(StoneOnView::Nothing));
            assert_eq!(ask(PlanesOwner::Builtin), Some(StoneOnView::Nothing));

            state.borrow_mut().has_design = false;
            assert_eq!(stone_on_view(&editor), Some(StoneOnView::Nothing));
            assert!(open_design().is_none());
            state.borrow_mut().has_design = true;

            state
                .borrow_mut()
                .apply(Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: Some(9.0),
                })
                .expect("the width is set");
            assert_ne!(stone_on_view(&editor), first);
            assert!(state.borrow_mut().undo().is_ok());
            assert_eq!(stone_on_view(&editor), first);

            let held = state.borrow_mut();
            assert!(stone_on_view(&editor).is_none());
            assert!(open_design().is_none());
            drop(held);
        });
    }

    #[test]
    fn a_library_row_gives_its_design_file_or_nothing() {
        let db = Database::new(Some(":memory:")).expect("an in-memory vault");
        let real = store_design_file(&db, "real.asc", ASC_TEXT.as_bytes().to_vec());
        let damaged = store_design_file(&db, "damaged.asc", b"not a design".to_vec());
        // A row with an angle table and no design file.
        let table = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Table Only".to_owned(),
                    url: "local://table-only".to_owned(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .expect("the entry saves");
        let rows = angle_table_record();
        db.save_diagram_detail(
            &FacetingDiagramDetail {
                refractive_index: rows.refractive_index,
                index_gear: rows.index_gear,
                angle_settings_table: rows.angle_settings,
                ..FacetingDiagramDetail::default()
            },
            table,
        )
        .expect("the detail saves");

        let design = library_design(&db, real).expect("the design file opens");
        assert_eq!(design.meta.gear_teeth, 96);
        assert!(library_design(&db, table).is_none());
        assert!(library_design(&db, damaged).is_none());
        assert!(library_design(&db, 9999).is_none());
    }
}
