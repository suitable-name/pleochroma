mod ends;

use super::*;
use pleochroma_cut_core::{
    ConstraintTier, Edit, History, PreformSpec, ScheduleMeta, native::RiRangeChoice,
};
use pleochroma_editor::ri_range::{THRESHOLD_VERSION, test_ranges};

pub(in crate::gui::editor::ri_range) fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// An editor that holds `design` as an opened file does.
pub(in crate::gui::editor::ri_range) fn editor_on(design: Design) -> EditorState {
    EditorState::fresh_from_session(EditorSession::with_history(design, History::new()))
}

/// One tier edit of `editor` that is an undo step of its own.
pub(in crate::gui::editor::ri_range) fn edit_a_tier(editor: &mut EditorState) {
    editor.nudge_angles(&[2], 0.5).expect("the nudge applies");
    editor.end_coalesce_run();
}

/// Picks the estimate in the RI range row, without what the field does after an edit.
pub(super) fn choose_estimate(editor: &mut EditorState) {
    let edit = Edit::SetRiRangeChoice {
        choice: RiRangeChoice::Estimate,
    };
    editor.session.apply(edit).expect("the choice applies");
}

/// The worker's design for what `editor` holds now, solved.
pub(super) fn held_of(editor: &EditorState) -> Held {
    let solved = editor.design.solve().expect("every tier is pinned");
    Held {
        snapshot: snapshot_of(&editor.design, Some(&solved), 1.768, None).expect("a snapshot"),
        basis: ResultBasis::of(&editor.session),
        generation: editor.current_generation(),
    }
}

/// Makes the worker of this thread hold `editor`'s design as solved; `low` is the low end of its
/// traced range, `None`: not traced yet.
pub(in crate::gui::editor::ri_range) fn hold(editor: &EditorState, low: Option<f64>) {
    let mut state = State::default();
    state.held = Some(held_of(editor));
    state.latest = low.map(range_low);
    STATE.set(state);
}

/// The designs the waiters of this thread's worker ask about, oldest first.
pub(in crate::gui::editor::ri_range) fn waiting_keys() -> Vec<DesignKey> {
    STATE.with(|state| state.waiting.iter().map(|(key, _)| key.clone()).collect())
}

/// A range with the given low bound and nothing else.
pub(in crate::gui::editor::ri_range) fn range_low(n_low: f64) -> Arc<RiRange> {
    Arc::new(test_ranges::range(1.5, Some(n_low), None))
}

/// A file library with one entry (a row revision needs a file-backed vault).
struct Library {
    directory: tempfile::TempDir,
    db: Arc<Mutex<Database>>,
    entry_id: i64,
}

impl Library {
    fn new() -> Self {
        let directory = tempfile::tempdir().expect("a scratch folder");
        let db = open_library(&directory);
        let entry_id = db
            .lock()
            .expect("the database lock is never poisoned in a test")
            .save_diagram_entry(&entry_titled("Stored"), "local-import")
            .expect("the entry saves");
        Self {
            directory,
            db,
            entry_id,
        }
    }

    /// The revision of the row as an editor that loads it now holds it.
    fn load(&self) -> CatalogueSource {
        CatalogueSource::capture(
            &self
                .db
                .lock()
                .expect("the database lock is never poisoned in a test"),
            self.entry_id,
        )
        .expect("the row reads")
        .expect("the row exists")
    }

    /// Another editor writes a side value of the row, which leaves `updated_at` alone.
    fn other_editor_writes_an_axis(&self, tilt_deg: f32) {
        self.db
            .lock()
            .expect("the database lock is never poisoned in a test")
            .set_preview_axis(
                self.entry_id,
                Some(pleochroma_vault::model::preview::PreviewAxis {
                    tilt_deg,
                    azimuth_deg: 120.0,
                    second_deg: None,
                }),
            )
            .expect("the axis saves");
    }
}

fn entry_titled(title: &str) -> pleochroma_vault::model::entry::FacetingDiagramEntry {
    pleochroma_vault::model::entry::FacetingDiagramEntry {
        title: title.to_string(),
        url: "local://stored.asc".to_string(),
        design_id: String::new(),
    }
}

fn open_library(directory: &tempfile::TempDir) -> Arc<Mutex<Database>> {
    let path = directory.path().join("vault.sqlite");
    Arc::new(Mutex::new(
        Database::new(path.to_str()).expect("the library opens"),
    ))
}

/// [`trace`] of a snapshot with its row, as the job of `start` runs it.
fn trace_job(
    job: &Snapshot,
    cancel: &AtomicBool,
    db: &std::sync::Weak<Mutex<Database>>,
) -> Option<Traced> {
    let store = job.saved.as_ref().map(|saved| (db, saved));
    trace(&job.design, &job.solved, job.n0, store, cancel)
}

fn stored_range(db: &Mutex<Database>, entry_id: i64) -> Option<StoredRiRange> {
    db.lock()
        .expect("the database lock is never poisoned in a test")
        .ri_range(entry_id)
        .expect("the lookup runs")
}

#[test]
fn a_design_without_tiers_or_without_a_solve_gives_no_snapshot() {
    let mut design = brilliant();
    let solved = design.solve().expect("every tier is pinned");
    assert!(snapshot_of(&design, Some(&solved), 1.76, None).is_some());
    assert!(snapshot_of(&design, None, 1.76, None).is_none());
    design.tiers.clear();
    assert!(snapshot_of(&design, Some(&solved), 1.76, None).is_none());
}

#[test]
fn the_snapshot_carries_the_index_and_the_library_row() {
    let design = brilliant();
    let solved = design.solve().expect("every tier is pinned");
    let library = Library::new();
    let row = library.load();
    let snapshot =
        snapshot_of(&design, Some(&solved), 1.768, Some(row.clone())).expect("a snapshot");
    assert_eq!(snapshot.saved, Some(row));
    assert!((snapshot.n0 - 1.768).abs() < f64::EPSILON);
    assert_eq!(snapshot.solved.len(), solved.len());
}

/// The editor stores the index its range was traced at, the way the batch does, so the batch
/// skips a design only while its material gives the same index.
#[test]
fn the_stored_row_carries_the_index_the_range_was_traced_at() {
    let library = Library::new();
    let mut range = range_low(1.6);
    Arc::make_mut(&mut range).n0 = 1.768;
    assert!(persist(&library.db, &library.load(), 99, &range).is_ok());
    let stored = stored_range(&library.db, library.entry_id).expect("a row was stored");
    assert_eq!(stored.planes_hash, 99);
    assert_eq!(stored.n0_e4, Some(ri_range::n0_key(1.768)));
    assert_eq!(stored.n0_e4, Some(17_680));
}

/// A second write replaces the stored row of the design.
#[test]
fn a_second_range_replaces_the_stored_one() {
    let library = Library::new();
    let (db, entry_id) = (&library.db, library.entry_id);
    let row = library.load();
    assert_eq!(persist(db, &row, 7, &range_low(1.6)), Ok(()));
    assert_eq!(persist(db, &row, 8, &range_low(1.7)), Ok(()));
    let replaced = stored_range(db, entry_id).expect("a row is stored");
    assert_eq!((replaced.planes_hash, replaced.n_low), (8, Some(1.7)));
    assert_eq!(replaced.threshold_version, i64::from(THRESHOLD_VERSION));
}

/// A range traced for a library row is stored only while the row is still the revision
/// the editor loaded. A row written meanwhile (saved again, or a side value only) keeps what it
/// has, and a row that is gone takes nothing.
#[test]
fn a_range_is_stored_only_against_the_row_revision_it_was_traced_for() {
    let library = Library::new();
    let (db, entry_id) = (&library.db, library.entry_id);
    let loaded = library.load();
    // The row moves on after the load (a save of other geometry under the same url).
    db.lock()
        .expect("the database lock is never poisoned in a test")
        .save_diagram_entry(&entry_titled("Saved elsewhere"), "local-import")
        .expect("the other save lands");
    assert_eq!(
        persist(db, &loaded, 7, &range_low(1.6)),
        Err(ENTRY_CHANGED),
        "a saved-again row is refused"
    );
    assert!(stored_range(db, entry_id).is_none(), "nothing was written");

    let reloaded = library.load();
    library.other_editor_writes_an_axis(30.0);
    assert_eq!(
        persist(db, &reloaded, 7, &range_low(1.6)),
        Err(ENTRY_CHANGED),
        "a changed side value is refused"
    );
    assert!(stored_range(db, entry_id).is_none(), "nothing was written");

    let current = library.load();
    assert!(
        persist(db, &current, 7, &range_low(1.6)).is_ok(),
        "the control"
    );
    assert_eq!(
        stored_range(db, entry_id).map(|row| row.planes_hash),
        Some(7)
    );
    db.lock()
        .expect("the database lock is never poisoned in a test")
        .delete_diagram_entry(entry_id)
        .expect("the row is deleted");
    assert!(
        persist(db, &current, 7, &range_low(1.6)).is_err(),
        "the row is gone"
    );
}

/// Two editors load one row; the second writes it and both traces finish out
/// of order. The reopened library holds the range of the second editor's design: the first
/// editor's late trace stores nothing. Fails when the revision is read at dispatch or at the
/// write instead of at the load, or when only the stamp is compared (the write is a side value).
#[test]
fn a_delayed_trace_of_another_editor_does_not_replace_the_newer_range() {
    let library = Library::new();
    let mut first = brilliant();
    first.material.name = Some("Sapphire".to_owned());
    let first_solved = first.solve().expect("every tier is pinned");
    let first_row = library.load();
    let first_job =
        snapshot_of(&first, Some(&first_solved), 1.768, Some(first_row)).expect("a snapshot");

    library.other_editor_writes_an_axis(40.0);
    let second_row = library.load();
    let second_job =
        snapshot_of(&first, Some(&first_solved), 1.9, Some(second_row)).expect("a snapshot");

    let weak = Arc::downgrade(&library.db);
    let live = AtomicBool::new(false);
    assert!(trace_job(&second_job, &live, &weak).is_some());
    assert!(
        trace_job(&first_job, &live, &weak).is_some(),
        "the late trace still gives its range to its own window"
    );

    let reopened = open_library(&library.directory);
    let stored = stored_range(&reopened, library.entry_id).expect("a row was stored");
    assert_eq!(
        stored.n0_e4,
        Some(19_000),
        "the second editor's range stays"
    );
}

/// The row an open design stores against is the revision it was loaded at,
/// also after another editor wrote the row, and only while the design is that saved design.
/// Fails when the revision is read when a result is computed.
#[test]
fn an_open_design_keeps_the_row_revision_it_was_loaded_at() {
    let library = Library::new();
    let mut editor = EditorState::fresh();
    editor.source_entry_id = Some(library.entry_id);
    let revision = editor.content_revision();
    editor
        .document_epoch()
        .seed_catalogue_source(library.load(), Some(revision));
    let loaded = library.load();
    library.other_editor_writes_an_axis(25.0);

    let held = saved_catalogue_source(&editor).expect("the design equals its loaded row");
    assert_eq!(
        held, loaded,
        "the revision of the load, not the row's newest"
    );
    assert_ne!(held, library.load());

    editor.source_entry_id = Some(library.entry_id + 1);
    assert!(saved_catalogue_source(&editor).is_none(), "another row");
    editor.source_entry_id = Some(library.entry_id);
    editor
        .document_epoch()
        .seed_catalogue_source(library.load(), None);
    assert!(
        saved_catalogue_source(&editor).is_none(),
        "a design that is not its row's geometry"
    );
    editor
        .document_epoch()
        .seed_catalogue_source(library.load(), Some(revision));
    editor.mark_metadata_edited();
    assert!(saved_catalogue_source(&editor).is_none(), "unsaved edits");
}

/// A library rename of this window marks the open design unsaved (its file
/// is behind the row) but the row still holds it, so the source of the open design and the one a
/// trace captured before the rename both store. A write of another window ends both. Fails when
/// `saved_catalogue_source` goes by the unsaved mark, or the store compares the loaded row
/// only.
#[test]
fn an_own_library_rename_keeps_the_open_design_storable() {
    use crate::gui::library::own_writes;
    let library = Library::new();
    let mut editor = EditorState::fresh();
    editor.source_entry_id = Some(library.entry_id);
    let revision = editor.content_revision();
    editor
        .document_epoch()
        .seed_catalogue_source(library.load(), Some(revision));
    let captured = library.load();
    {
        let db = library
            .db
            .lock()
            .expect("the database lock is never poisoned in a test");
        let before = own_writes::loaded(&db, library.entry_id);
        own_writes::keeping_design(&db, &[library.entry_id], || {
            db.rename_diagram_entry(library.entry_id, "Renamed here")
        })
        .expect("renames");
        let after = own_writes::loaded(&db, library.entry_id);
        drop(db);
        assert_ne!(before, after, "the rename moves the revision");
    }
    // What `rebind_catalogue_edit` does to the open document.
    editor.mark_metadata_edited();
    editor
        .document_epoch()
        .carry_for_test(revision, editor.content_revision());

    let held = saved_catalogue_source(&editor).expect("the row still holds the design");
    assert!(persist(&library.db, &held, 1, &range_low(1.6)).is_ok());
    assert!(persist(&library.db, &captured, 2, &range_low(1.6)).is_ok());

    let other = open_library(&library.directory);
    other
        .lock()
        .expect("the database lock is never poisoned in a test")
        .rename_diagram_entry(library.entry_id, "Renamed elsewhere")
        .expect("renames");
    assert_eq!(
        persist(&library.db, &held, 3, &range_low(1.6)),
        Err(ENTRY_CHANGED)
    );
    assert_eq!(
        persist(&library.db, &captured, 3, &range_low(1.6)),
        Err(ENTRY_CHANGED)
    );
}

/// What became of a traced range is one of three answers, and a stopped run has none.
#[test]
fn a_trace_says_whether_its_range_was_stored() {
    let library = Library::new();
    let (db, entry_id) = (Arc::clone(&library.db), library.entry_id);
    let mut design = brilliant();
    design.material.name = Some("Sapphire".to_owned());
    let solved = design.solve().expect("every tier is pinned");
    let row = library.load();
    let held = Arc::downgrade(&db);
    let gone = std::sync::Weak::new();
    let run = |store, cancelled: bool| {
        trace(&design, &solved, 1.768, store, &AtomicBool::new(cancelled))
            .map(|(_, storing)| storing)
    };

    // Without a handle or without a saved row nothing is passed on.
    assert_eq!(run(None, false), Some(Storing::NotAsked));
    assert_eq!(run(Some((&gone, &row)), false), Some(Storing::NotAsked));
    assert_eq!(run(Some((&held, &row)), false), Some(Storing::Stored));
    assert!(stored_range(&db, entry_id).is_some());
    assert_eq!(run(Some((&held, &row)), true), None);
    library.other_editor_writes_an_axis(3.0);
    assert_eq!(
        run(Some((&held, &row)), false),
        Some(Storing::Refused(ENTRY_CHANGED))
    );
}

/// A run that was cancelled stores nothing even when its range comes from the cache.
#[test]
fn a_cancelled_trace_of_a_cached_range_stores_nothing() {
    let library = Library::new();
    let (db, entry_id) = (Arc::clone(&library.db), library.entry_id);
    let mut design = brilliant();
    design.material.name = Some("Sapphire".to_owned());
    let solved = design.solve().expect("every tier is pinned");
    let row = library.load();
    // A first, uncancelled run fills the cache (and stores nothing: no row to store for).
    let weak = Arc::downgrade(&db);
    let plain = trace(&design, &solved, 1.768, None, &AtomicBool::new(false));
    assert!(matches!(plain, Some((_, Storing::NotAsked))));
    assert!(stored_range(&db, entry_id).is_none());
    // The same design again, for a library row, but cancelled: the cache would answer.
    let store = Some((&weak, &row));
    assert!(trace(&design, &solved, 1.768, store, &AtomicBool::new(true)).is_none());
    assert!(
        stored_range(&db, entry_id).is_none(),
        "a cancelled run wrote"
    );
    // Not cancelled, it stores.
    let stored = trace(&design, &solved, 1.768, store, &AtomicBool::new(false));
    assert!(matches!(stored, Some((_, Storing::Stored))));
    assert!(stored_range(&db, entry_id).is_some());
}

/// The trace runs on a thread that outlives its window: it takes a weak handle only, so a
/// range is still traced when the last strong library handle is gone, and the launch never
/// gains one by tracing.
#[test]
fn a_trace_holds_the_library_weakly_and_still_traces_without_it() {
    let library = Library::new();
    let mut design = brilliant();
    design.material.name = Some("Sapphire".to_owned());
    let solved = design.solve().expect("every tier is pinned");
    let row = library.load();
    let weak = Arc::downgrade(&library.db);
    drop(library);
    assert!(weak.upgrade().is_none(), "the library handle is gone");
    let traced = trace(
        &design,
        &solved,
        1.768,
        Some((&weak, &row)),
        &AtomicBool::new(false),
    );
    assert!(
        matches!(traced, Some((_, Storing::NotAsked))),
        "the range is still traced without a library to store it in"
    );
}

#[test]
fn the_cache_returns_what_was_put_and_forgets_the_oldest() {
    // Slots far from anything another test uses.
    let base = 0xFEED_0000_u64;
    let capacity = u64::try_from(CACHE_CAPACITY).expect("a small count");
    for offset in 0..=capacity {
        cache_put(base + offset, range_low(1.6));
    }
    assert!(cache_get(base + capacity).is_some());
    assert!(cache_get(base).is_none(), "the oldest slot went first");
    let again = range_low(1.7);
    cache_put(base + 1, Arc::clone(&again));
    assert_eq!(cache_get(base + 1).as_deref(), Some(&*again));
}

#[test]
fn a_cancelled_trace_gives_nothing_and_caches_nothing() {
    let mut design = brilliant();
    design.material.name = Some("Sapphire".to_owned());
    let solved = design.solve().expect("every tier is pinned");
    // The cache is shared by the whole test program: no other test traces this index.
    let n0 = 1.4321;
    let stone = SolvedStone::new(&design, &solved).expect("fits");
    let key = ri_range::cache_key(stone.finished(), n0);

    let cancel = AtomicBool::new(true);
    assert!(trace(&design, &solved, n0, None, &cancel).is_none());
    assert!(cache_get(key).is_none(), "a cancelled trace cached a range");

    assert!(trace(&design, &solved, n0, None, &AtomicBool::new(false)).is_some());
    assert!(cache_get(key).is_some());
}

#[test]
fn a_snapshot_with_a_short_mast_list_traces_nothing() {
    let design = brilliant();
    let solved = design.solve().expect("every tier is pinned");
    let cancel = AtomicBool::new(false);
    let short = &solved[..solved.len() - 1];
    assert!(trace(&design, short, 1.768, None, &cancel).is_none());
}

/// A Save attaches its row to the held stone when the saved design has the same stone, also
/// after a choice of the RI range row, which moves no facet.
#[test]
fn a_save_after_a_choice_stores_the_range() {
    let mut st = editor_on(brilliant());
    let mut held = held_of(&st);
    let library = Library::new();
    let row = library.load();
    let first = attach_saved(&held, &st.current_design_id(), row.clone()).expect("the same stone");
    assert_eq!(first.saved, Some(row.clone()));

    let before = st.current_design_id();
    choose_estimate(&mut st);
    assert!(held.basis.carry_over(&before, &st.session));
    let attached = attach_saved(&held, &st.current_design_id(), row.clone());
    assert_eq!(
        attached.as_ref().and_then(|snapshot| snapshot.saved.clone()),
        Some(row.clone())
    );

    held.snapshot = Arc::new(attached.expect("the same stone"));
    assert!(
        attach_saved(&held, &st.current_design_id(), row.clone()).is_none(),
        "already holds this row revision"
    );
    library.other_editor_writes_an_axis(10.0);
    let again = attach_saved(&held, &st.current_design_id(), library.load())
        .expect("a Save wrote the row again: the newer revision replaces the older one");
    assert_eq!(again.saved, Some(library.load()));
    edit_a_tier(&mut st);
    assert!(
        attach_saved(&held, &st.current_design_id(), row).is_none(),
        "another stone"
    );
}

/// The RI range's Save listener is registered by the editor setup AFTER
/// `reset_for_new_window` (which drops every save listener), so it survives into the window and
/// a second window starts with exactly one.
#[test]
fn the_save_listener_is_registered_after_the_window_reset_and_survives_it() {
    use crate::gui::editor::native_io::{reset_for_new_window, save_listener_count};
    reset_for_new_window();
    listen_for_saves();
    assert_eq!(save_listener_count(), 1);
    // A new window resets, then registers again: one listener, not two and not none.
    reset_for_new_window();
    assert_eq!(
        save_listener_count(),
        0,
        "the reset drops it, so it must register after it"
    );
    listen_for_saves();
    assert_eq!(save_listener_count(), 1);
    reset_for_new_window();
}

#[test]
fn latest_is_empty_until_a_result_for_the_current_design_lands() {
    STATE.set(State::default());
    assert!(latest().is_none());
    let range = range_low(1.63);
    STATE.with_mut(|state| state.latest = Some(Arc::clone(&range)));
    assert_eq!(latest().as_deref(), Some(&*range));
    STATE.set(State::default());
}

#[test]
fn a_run_that_is_let_go_stops_its_work() {
    use crate::gui::window_local::release_all;

    let released = Arc::new(AtomicBool::new(false));
    let mut state = State::default();
    assert!(state.cancel.is_none());
    state.cancel = Some(Arc::clone(&released));
    STATE.set(state);
    release_all();
    assert!(released.load(Ordering::Relaxed));

    let replaced = Arc::new(AtomicBool::new(false));
    let mut state = State::default();
    assert!(state.cancel.is_none());
    state.cancel = Some(Arc::clone(&replaced));
    STATE.set(state);
    STATE.set(State::default());
    assert!(replaced.load(Ordering::Relaxed));

    drop(State::default());
    release_all();
}
