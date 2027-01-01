//! Jobs that outlive their page, and the history stamp an Open is checked against
//! (saving, opening, comparing).

use super::{
    super::{Identity, Page, PageStep, edit_stamp, page_step, setup_variants, store},
    UUID_A, UUID_B, changed_everywhere, memory_db, pictures::listed, round_brilliant, save,
    session_of, steeper_crown, summary,
};
use crate::{
    MainWindow, VariantsModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::state::EditorState,
        solid_preview::preview_state::{NullSink, SolidLastSolved, SolidPreviewState},
    },
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::variants::replacement_edit;
use slint::{ComponentHandle, Model};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

#[test]
fn another_design_ends_the_page_and_an_edit_does_not() {
    for ((showing, stale), wanted) in [
        ((true, false), PageStep::Nothing),
        ((false, false), PageStep::Nothing),
        ((true, true), PageStep::ListAgain),
        ((false, true), PageStep::StartOver),
    ] {
        assert_eq!(page_step(showing, stale), wanted, "{showing} {stale}");
    }
    let page = Page {
        uuid: Some(UUID_A.to_owned()),
        epoch: 0,
        ..Page::default()
    };
    let identity = |uuid: Option<&str>, epoch: u64| Identity {
        has_design: uuid.is_some(),
        uuid: uuid.map(str::to_owned),
        epoch,
    };
    assert!(!page.is_about_another(&identity(Some(UUID_A), 0)));
    for other in [
        identity(Some(UUID_A), 1),
        identity(Some(UUID_B), 0),
        identity(None, 0),
    ] {
        assert!(page.is_about_another(&other));
    }
}

#[test]
fn the_view_hears_of_another_design_through_its_model() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("a window");
        let mut fresh = EditorState::fresh_from_session(session_of(round_brilliant()));
        fresh.file_extras.metadata.id = UUID_B.to_owned();
        let state = Rc::new(RefCell::new(fresh));
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let solid_last_solved: SolidLastSolved = Arc::new(Mutex::new(None));
        let handle = setup_variants(
            &ui,
            &state,
            &render_ctx,
            &SolidPreviewState::new(Arc::new(NullSink)),
            &solid_last_solved,
        );
        let deps = handle.upgrade().expect("the window lives");
        deps.page
            .borrow_mut()
            .start_over(Some(UUID_A.to_owned()), 0);
        deps.rows
            .update(listed(&[summary(1, "One", 10, None, None)], None));
        let model = ui.global::<VariantsModel>();
        model.set_form_mode(2);
        model.set_loaded(true);

        // While the editor state is held, nothing changes.
        let held = state.borrow_mut();
        model.invoke_design_moved();
        drop(held);
        assert_eq!(model.get_form_mode(), 2);
        assert_eq!(deps.rows.row_count(), 1);

        model.invoke_design_moved();
        assert_eq!(model.get_form_mode(), 0);
        assert_eq!(deps.rows.row_count(), 0);
        assert!(!model.get_loaded());
        assert_eq!(deps.page.borrow().uuid.as_deref(), Some(UUID_B));

        let ticket = deps.page.borrow().ticket();
        model.invoke_design_moved();
        assert_eq!(deps.page.borrow().ticket(), ticket, "the same design");
    });
}

/// The page's rows and the parent of the next save follow the shared branch
/// rules: deleting another variant keeps the branch, deleting the branch itself forgets it,
/// and neither the same design opened again nor another design with the same ids inherits it.
#[test]
fn the_branch_survives_other_deletes_and_belongs_to_one_opening() {
    let db = memory_db();
    let first = save(&db, UUID_A, "First", &round_brilliant(), None, 10);
    let second = save(&db, UUID_A, "Second", &steeper_crown(), Some(first), 20);
    let mut page = Page {
        uuid: Some(UUID_A.to_owned()),
        ..Page::default()
    };
    // "Second" was opened, so the next save is made from it.
    page.branch.set(UUID_A, 0, second);
    let parent = page.branch.get(UUID_A, 0);
    let third = save(&db, UUID_A, "Third", &changed_everywhere(), parent, 30);
    let listed = |page: &Page, epoch: u64| -> Vec<(i64, String, bool)> {
        page.rows(epoch, 40)
            .into_iter()
            .map(|row| (row.id, row.parent, row.opened_from))
            .collect()
    };

    store::delete(&db, first).expect("deleted");
    page.branch.forget(first);
    page.list = store::list(&db, UUID_A).expect("listed");
    assert_eq!(
        listed(&page, 0),
        vec![
            (third, "from: Second".to_owned(), false),
            (second, String::new(), true),
        ]
    );

    // The same design opened again has no branch.
    assert!(listed(&page, 1).iter().all(|row| !row.2));
    // Nor has another design whose variant has the same id.
    page.start_over(Some(UUID_B.to_owned()), 0);
    page.list = vec![summary(second, "Other", 50, None, None)];
    assert_eq!(listed(&page, 0), vec![(second, String::new(), false)]);

    // Back on the first design, deleting the branch variant forgets it.
    page.start_over(Some(UUID_A.to_owned()), 0);
    page.list = store::list(&db, UUID_A).expect("listed");
    assert!(listed(&page, 0)[1].2, "the control: still the branch");
    store::delete(&db, second).expect("deleted");
    page.branch.forget(second);
    page.list = store::list(&db, UUID_A).expect("listed");
    assert_eq!(listed(&page, 0), vec![(third, String::new(), false)]);
    assert_eq!(page.branch.get(UUID_A, 0), None);
}

/// A save, rename, note, delete, open or comparison that started before
/// the page started over (another design, the same file opened again) is stale when it
/// answers: it cannot unlock the new page, close its form or move its branch. The page's own
/// new jobs are current, and the branch memory survives the restart.
#[test]
fn a_job_started_before_the_page_started_over_is_stale() {
    let mut page = Page {
        uuid: Some(UUID_A.to_owned()),
        busy: true,
        ..Page::default()
    };
    page.branch.set(UUID_A, 0, 7);
    let old = page.ticket();
    assert!(page.is_current(old), "a job answers on its own page");

    page.start_over(Some(UUID_B.to_owned()), 1);
    assert!(!page.busy, "the new page is not busy");
    assert!(!page.is_current(old), "the old job's answer is dropped");
    assert!(page.is_current(page.ticket()), "a new job is current");
    assert_eq!(page.uuid.as_deref(), Some(UUID_B));
    assert_eq!(page.branch.get(UUID_A, 0), Some(7), "the branch is kept");

    // A second restart makes the job of the first new page stale as well.
    let second = page.ticket();
    page.start_over(Some(UUID_A.to_owned()), 2);
    assert!(!page.is_current(second));
}

/// The stamp an Open is checked against changes with every edit, undo
/// and redo, so a variant that was loading while the cutter edited inside the same design
/// epoch is refused instead of overwriting the edit.
#[test]
fn the_history_stamp_moves_with_every_edit_undo_and_redo() {
    let base = round_brilliant();
    let mut session = session_of(base.clone());
    let start = edit_stamp(&session);
    assert_eq!(start, edit_stamp(&session), "reading changes nothing");

    let first = replacement_edit(&base, &steeper_crown())
        .expect("accepted")
        .expect("differs");
    session.try_apply(first).expect("applied");
    let after_first = edit_stamp(&session);
    assert_ne!(after_first, start, "an edit moves the stamp");

    let second = replacement_edit(&session.design, &changed_everywhere())
        .expect("accepted")
        .expect("differs");
    session.try_apply(second).expect("applied");
    let after_second = edit_stamp(&session);
    assert_ne!(after_second, after_first);

    session.undo().expect("undo").expect("undone");
    assert_eq!(
        edit_stamp(&session),
        after_first,
        "undo returns to the step"
    );
    session.redo().expect("redo").expect("redone");
    assert_eq!(edit_stamp(&session), after_second);
}
