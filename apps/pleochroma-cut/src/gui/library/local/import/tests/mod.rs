//! Tests of the import pipeline: the batch loop and its per-file panic guard, the recursive
//! folder scan and the remembered save folder. Topic-specific groups live in the submodules.

mod approval;
mod collisions;
mod design_files;
mod foreign_formats;
mod measure;
mod old_layout;
mod perf;
mod provenance;
mod scan_plan;

use super::{
    folder_memory::{last_import_directory, last_save_folder},
    listing::ScannedFile,
    pipeline::{PANIC_ON, RunOutcome, import_path, import_plan_observed},
    plan::plan_import,
    report::PickReport,
    scan::{MAX_RECURSE_DEPTH, Walk, scan_import},
};
use crate::{
    gui::{
        background::guarded,
        library::local::helpers::test_support::{
            TestFolder, VALID_ASC, open_temp_db, temp_db_path_for_test, temp_dir_for_test,
        },
    },
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{DesignExtras, design_to_string},
};
use pleochroma_formats::asc::hostile_inputs::HOSTILE_ASC;
use pleochroma_vault::{db::sqlite::Database, model::filter::RangeFilter};
use std::{
    cell::Cell,
    collections::HashSet,
    ops::Deref,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::SystemTime,
};

/// The text of a design file for the standard round brilliant on a block of `half_width`.
fn design_text(half_width: f64) -> String {
    let design = Design::new(
        PreformSpec::block(half_width, 1.0, half_width),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design_to_string(&design, None, &DesignExtras::default()).expect("serializes")
}

/// Writes `text` to `path` with the modification time `stamp`.
fn write_stamped(path: &Path, text: &str, stamp: SystemTime) {
    std::fs::write(path, text).expect("write");
    std::fs::File::options()
        .write(true)
        .open(path)
        .expect("open")
        .set_modified(stamp)
        .expect("set the time");
}

/// The files the production scan ([`scan_import`]) finds at `path`, without its report lines.
fn collect_import_candidates(path: &Path, recurse: bool) -> Result<Vec<PathBuf>, String> {
    scan_import(path, recurse, &AtomicBool::new(false)).map(|scan| paths_of(scan.files))
}

/// The paths of `files`, without their design files.
fn paths_of(files: Vec<ScannedFile>) -> Vec<PathBuf> {
    files.into_iter().map(|file| file.path).collect()
}

/// A file whose reading panics is one failed line; the files around it are imported.
#[test]
fn a_file_that_panics_while_it_is_read_fails_alone() {
    let dir = temp_dir_for_test("reader_panic");
    for (name, title) in [("a.asc", "Alpha"), ("b.asc", "Bravo"), ("c.asc", "Gamma")] {
        let text = VALID_ASC.replace("Round Trichecker-12", title);
        std::fs::write(dir.join(name), text).expect("write");
    }
    std::fs::write(dir.join("d.asc"), "not an asc file").expect("write d.asc");
    let db = open_temp_db(temp_db_path_for_test("reader_panic"));

    PANIC_ON.set(Some("b.asc".to_owned()));
    let outcome = import_path(&db, &dir, false, |_| {});
    PANIC_ON.set(None);

    assert_eq!(outcome.report.imported_ids().len(), 2);
    let failed = &outcome.report.failed;
    assert_eq!(failed.len(), 2, "{failed:?}");
    assert_eq!(failed[0], "b.asc (internal error: deliberate)");
    assert!(failed[1].starts_with("d.asc (parse error: "), "{failed:?}");
    assert!(outcome.report.has_failures());
    let guard = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for (name, stored) in [("a.asc", true), ("b.asc", false), ("c.asc", true)] {
        let found = guard.local_entry_id_for_file_name(name).expect("reads");
        assert_eq!(found.is_some(), stored, "{name}");
    }
    drop(guard);

}

/// A batch with one good and one unparseable file imports the good one, records the bad
/// one as a failure, and reports progress for both.
#[test]
fn import_path_continues_after_one_file_fails_to_parse() {
    let dir = temp_dir_for_test("parse_fail");
    std::fs::write(dir.join("good.asc"), VALID_ASC).expect("write good.asc");
    std::fs::write(dir.join("bad.asc"), "not an asc file").expect("write bad.asc");

    let db = open_temp_db(temp_db_path_for_test("parse_fail"));

    let mut progress_calls = 0usize;
    let outcome = import_path(&db, &dir, false, |_done| {
        progress_calls += 1;
    });
    let summary = outcome.report.summary();

    assert!(
        summary.contains("Imported 1 design. 1 file was not imported (bad.asc"),
        "summary was: {summary}"
    );
    assert_eq!(
        outcome.report.imported_ids().len(),
        1,
        "exactly the one successfully-imported file's id must be reported"
    );
    assert_eq!(
        progress_calls, 2,
        "on_progress must still fire once per candidate file, good AND bad"
    );

}

/// A file counts once it was stored or once it failed, also when it was gone before it
/// could be read.
#[test]
fn progress_counts_a_file_when_it_is_done() {
    for (label, removed, during) in [
        ("counts_all", false, &[0, 1, 2][..]),
        ("counts_gone", true, &[0, 2][..]),
    ] {
        let dir = temp_dir_for_test(label);
        std::fs::write(dir.join("a.asc"), VALID_ASC).expect("write a.asc");
        std::fs::write(dir.join("b.asc"), "not an asc file").expect("write b.asc");
        std::fs::write(dir.join("c.asc"), VALID_ASC).expect("write c.asc");
        let db = open_temp_db(temp_db_path_for_test(label));
        let never = AtomicBool::new(false);
        let plan = plan_import(&db, &dir, false, &never).expect("plan");
        if removed {
            std::fs::remove_file(dir.join("b.asc")).expect("remove b.asc");
        }

        let last = Cell::new(0);
        let mut seen = Vec::new();
        import_plan_observed(
            &db,
            plan,
            PickReport::default(),
            &never,
            |done| last.set(done),
            |_| seen.push(last.get()),
        );

        assert_eq!(seen, during, "{label}");
        assert_eq!(last.get(), 3, "{label}");
    }
}

/// Every file of a folder of hostile inputs is imported or named in the report.
#[test]
fn every_hostile_input_is_imported_or_named() {
    let dir = temp_dir_for_test("hostile");
    for (name, text) in HOSTILE_ASC {
        std::fs::write(dir.join(format!("{name}.asc")), text).expect("write");
    }
    let db = open_temp_db(temp_db_path_for_test("hostile"));

    let outcome = guarded("the hostile import", || {
        import_path(&db, &dir, true, |_| {})
    })
    .expect("the import does not panic");

    let report = &outcome.report;
    let counted = report.imported_ids().len() + report.unchanged_ids().len() + report.failed.len();
    assert_eq!(counted, HOSTILE_ASC.len(), "{}", report.summary());
    for (name, _) in HOSTILE_ASC {
        let file = format!("{name}.asc");
        let stored = db
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .local_entry_id_for_file_name(&file)
            .expect("reads")
            .is_some();
        let start = format!("{file} ");
        let named = report
            .failed
            .iter()
            .filter(|line| line.starts_with(&start))
            .count();
        assert_eq!(usize::from(stored) + named, 1, "{file}: {:?}", report.failed);
    }
    verify_every_imported_id_reads_back(&db, report.imported_ids());
}

/// The recursion contract of `import_path`, for tests: with `recurse: false`, a file that
/// only exists one level down is invisible; with `recurse: true`, the exact same
/// folder yields it too.
#[test]
fn import_path_recurses_into_subfolders_only_when_requested() {
    let dir = temp_dir_for_test("recurse");
    std::fs::write(dir.join("top.asc"), VALID_ASC).expect("write top.asc");
    let sub = dir.join("sub");
    std::fs::create_dir_all(&sub).expect("create subfolder");
    std::fs::write(sub.join("nested.asc"), VALID_ASC).expect("write nested.asc");

    let flat_db = open_temp_db(temp_db_path_for_test("recurse_flat"));
    let flat_summary = import_path(&flat_db, &dir, false, |_| {})
        .report
        .summary();
    assert!(
        flat_summary.contains("Imported 1 design."),
        "non-recursive import must see only top.asc: {flat_summary}"
    );

    let deep_db = open_temp_db(temp_db_path_for_test("recurse_deep"));
    let deep_summary = import_path(&deep_db, &dir, true, |_| {})
        .report
        .summary();
    assert!(
        deep_summary.contains("Imported 2 designs."),
        "recursive import must see both top.asc and sub/nested.asc: {deep_summary}"
    );

}

/// The depth backstop in [`Walk`], exercised directly with
/// a small `max_depth` rather than building 32 real nested folders to hit
/// [`MAX_RECURSE_DEPTH`].
#[test]
fn collect_design_files_recursive_stops_at_max_depth() {
    let root = temp_dir_for_test("depth");
    let level1 = root.join("level1");
    let level2 = level1.join("level2");
    std::fs::create_dir_all(&level2).expect("create nested folders");
    std::fs::write(level1.join("shallow.asc"), VALID_ASC).expect("write shallow.asc");
    std::fs::write(level2.join("deep.asc"), VALID_ASC).expect("write deep.asc");

    let mut visited = HashSet::new();
    let mut out = Vec::new();
    // Entering at depth 1 with max_depth 1: `level1` itself is walked (its own
    // depth is within budget), but `level2` one level further down is not.
    let mut notes = Vec::new();
    let mut problems = Vec::new();
    Walk {
        recurse: true,
        max_depth: 1,
        visited: &mut visited,
        files: &mut out,
        notes: &mut notes,
        problems: &mut problems,
        stop: &AtomicBool::new(false),
    }
    .enter(&level1, 1);

    assert_eq!(
        out.len(),
        1,
        "only the depth-1 file should be found, not the depth-2 one: {out:?}"
    );
    assert!(out[0].path.ends_with("shallow.asc"));

}

/// The symlink-loop guard in [`Walk`].
///
/// A directory symlink back to an ancestor must not be followed forever, nor make `real.asc`
/// show up twice. The test skips itself when the platform refuses to create the symlink (on
/// Windows that needs Developer Mode or an elevated process).
#[test]
fn collect_design_files_recursive_guards_against_a_symlink_loop() {
    let root = temp_dir_for_test("symlink_loop");
    std::fs::write(root.join("real.asc"), VALID_ASC).expect("write real.asc");
    let link_path = root.join("loop_back");

    #[cfg(windows)]
    let symlink_result = std::os::windows::fs::symlink_dir(&root, &link_path);
    #[cfg(not(windows))]
    let symlink_result = std::os::unix::fs::symlink(&root, &link_path);

    if let Err(e) = symlink_result {
        pleochroma_cut_test_support::skip::report(
            "collect_design_files_recursive_guards_against_a_symlink_loop",
            &format!("no directory symlink ({e})"),
        );
        return;
    }

    let mut visited = HashSet::new();
    let mut out = Vec::new();
    let mut notes = Vec::new();
    let mut problems = Vec::new();
    Walk {
        recurse: true,
        max_depth: MAX_RECURSE_DEPTH,
        visited: &mut visited,
        files: &mut out,
        notes: &mut notes,
        problems: &mut problems,
        stop: &AtomicBool::new(false),
    }
    .enter(&root, 0);

    assert_eq!(
        out.len(),
        1,
        "the symlink loop must not cause real.asc to be found more than once: {out:?}"
    );

}

// --- last_save_folder ---

/// A settings store in a folder of its own. A pending write lands before the folder goes.
struct TestSettings {
    store: Arc<SettingsPersister>,
    folder: TestFolder,
}

impl Deref for TestSettings {
    type Target = Arc<SettingsPersister>;

    fn deref(&self) -> &Self::Target {
        &self.store
    }
}

impl Drop for TestSettings {
    fn drop(&mut self) {
        self.store.flush();
    }
}

fn temp_settings_store(label: &str) -> TestSettings {
    let folder = temp_dir_for_test(label);
    let store = Arc::new(SettingsPersister::spawn(
        folder.join("settings.toml"),
        SettingsFile::default(),
    ));
    TestSettings { store, folder }
}

#[test]
fn the_settings_of_a_test_are_gone_after_it() {
    let store = temp_settings_store("gone");
    store.update(|s| s.settings.recent_native_files.push("/older/design.psdd".to_owned()));
    let folder = store.folder.to_path_buf();
    drop(store);
    assert!(!folder.exists(), "{}", folder.display());
}

#[test]
fn last_save_folder_returns_none_when_nothing_recorded() {
    let store = temp_settings_store("none");
    assert!(last_save_folder(&store).is_none());
}

#[test]
fn the_remembered_folder_is_handed_over_without_a_look_at_the_disk() {
    let store = temp_settings_store("import_folder");
    let there = temp_dir_for_test("import_folder");
    let there_text = there.display().to_string();
    for (stored, expected) in [
        // A share that cannot be reached: a look at the disk would answer `None`.
        ("\\\\nas\\designs", Some(PathBuf::from("\\\\nas\\designs"))),
        (there_text.as_str(), Some(there.to_path_buf())),
        ("", None),
    ] {
        store.update(|s| stored.clone_into(&mut s.settings.last_import_directory));
        assert_eq!(last_import_directory(&store), expected, "{stored:?}");
    }
}

#[test]
fn last_save_folder_returns_the_most_recent_entrys_parent_directory() {
    let store = temp_settings_store("some");
    let saved_dir = temp_dir_for_test("last_save_folder");
    let saved_file = saved_dir.join("design.psdd");
    store.update(|s| {
        s.settings.recent_native_files = vec![
            saved_file.display().to_string(),
            "/some/older/design.psdd".to_string(),
        ];
    });

    assert_eq!(
        last_save_folder(&store),
        Some(saved_dir.to_path_buf()),
        "must use the FIRST (most recent) entry, not an older one"
    );
}

/// Runs [`import_path`], for tests, recursively over `dir` on its own thread, catching a panic.
///
/// Unlike the guard around the reading of one file, this covers the whole batch. `Err`
/// carries the panic message.
fn run_import_catching_panics(
    db: &Arc<Mutex<Database>>,
    dir: &std::path::Path,
) -> Result<RunOutcome, String> {
    let db = Arc::clone(db);
    let dir = dir.to_path_buf();
    let handle = std::thread::spawn(move || {
        guarded("running an import in a test", || {
            import_path(&db, &dir, true, |_| {})
        })
    });
    handle
        .join()
        .expect("the import thread itself must not panic while being joined")
}

/// Reads each of `ids` back the way the library does.
///
/// It uses [`Database::get_diagram_full`], [`Database::get_diagram_full_meta`],
/// [`Database::get_preview_material`] and a keyset [`Database::search_diagrams_page`] lookup
/// that must land on that id. An unfiltered [`Database::search_diagrams`] is capped and could
/// hide a high id, so it is not used.
fn verify_every_imported_id_reads_back(db: &Arc<Mutex<Database>>, ids: &[i64]) {
    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for &id in ids {
        let full = conn
            .get_diagram_full(id)
            .unwrap_or_else(|e| panic!("get_diagram_full({id}) failed: {e}"));
        assert!(
            full.is_some(),
            "imported id {id} must read back via get_diagram_full"
        );
        let meta = conn
            .get_diagram_full_meta(id)
            .unwrap_or_else(|e| panic!("get_diagram_full_meta({id}) failed: {e}"));
        assert!(
            meta.is_some(),
            "imported id {id} must read back via get_diagram_full_meta"
        );
        conn.get_preview_material(id)
            .unwrap_or_else(|e| panic!("get_preview_material({id}) failed: {e}"));
        let page = conn
            .search_diagrams_page("", None, None, &RangeFilter::default(), Some(id - 1), 1)
            .unwrap_or_else(|e| panic!("search_diagrams_page around id {id} failed: {e}"));
        assert_eq!(
            page.first().map(|item| item.id),
            Some(id),
            "the library search/list query must find imported id {id} immediately after id - 1"
        );
    }
    // The unfiltered query that `refresh_after_library_change` runs after every import.
    conn.search_diagrams("", None, None, &RangeFilter::default())
        .expect("the library's own unfiltered search_diagrams must still succeed");
}
