//! Repairs of stored rows that need the app's own geometry. Each runs once per library.

use crate::{
    LibraryModel, MainWindow,
    bridge::library::source::LibrarySource,
    gui::{
        background::{Lost, run_in_background, settled},
        editor::variants,
        library::local::{apply_concave_rows, refresh_after_library_change},
        vault_desk::{self, Vault},
    },
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex, PoisonError};
use tracing::warn;

/// Repairs the library of this window in the background and shows the list again when a row
/// changed.
pub(in crate::gui) fn start(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let db = Arc::clone(db);
    let source = Arc::clone(source);
    vault_desk::write(
        ui,
        |vault| vault.write(repair),
        move |ui: &MainWindow, answer| land(ui, &db, &source, answer),
    );
    // A job of its own behind the first: the two touch different tables.
    if let Some(vault) = vault_desk::vault() {
        run_in_background(
            "library-variant-pictures",
            ui,
            move || redraw_variants(&vault, &draw_variant),
            land_pictures,
        );
    }
}

/// The picture of the design a variant keeps as `text`; `None` when the text does not read or
/// the design cannot be drawn.
fn draw_variant(text: &str) -> Option<Vec<u8>> {
    let loaded = pleochroma_cut_core::native::design_from_str(text).ok()?;
    variants::picture_png(&loaded.design)
}

/// Draws the stored pictures of concave variants again, once per library, and says how many
/// were written. No lock is held while drawing.
fn redraw_variants(
    vault: &Vault,
    draw: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<usize, String> {
    let waiting = vault
        .read(|db| -> anyhow::Result<Option<Vec<(i64, String)>>> {
            if db.variant_pictures_checked()? {
                return Ok(None);
            }
            db.variants_to_redraw().map(Some)
        })
        .map_err(|error| format!("{error:#}"))?;
    let Some(waiting) = waiting else {
        return Ok(0);
    };
    let pictures: Vec<(i64, Option<Vec<u8>>)> = waiting
        .iter()
        .map(|(variant_id, text)| (*variant_id, draw(text)))
        .collect();
    vault
        .write(|db| db.store_redrawn_variants(&pictures))
        .map_err(|error| format!("{error:#}"))?;
    Ok(pictures.len())
}

/// Shows the new pictures. A failure is logged; the next start tries again.
fn land_pictures(ui: &MainWindow, answer: Result<Result<usize, String>, Lost>) {
    match settled(answer, "The pictures of the variants could not be drawn again") {
        Ok(0) => {}
        Ok(_) => variants::pictures_changed(ui),
        Err(reason) => warn!("{reason}"),
    }
}

/// The entries the repairs changed. A failure is logged and gives none; the next start tries
/// again.
fn repair(db: &Database) -> Vec<i64> {
    db.repair_concave_rows(&apply_concave_rows)
        .unwrap_or_else(|error| {
            warn!("the concave tiers of the library could not be repaired: {error:#}");
            Vec::new()
        })
}

/// Shows the list again after a repair changed a row, and loads the design on screen (or the
/// one that is loading) again when it is one of them: no revision stamp moved.
fn land(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    answer: Result<Vec<i64>, Lost>,
) {
    let repaired = match answer {
        Ok(repaired) => repaired,
        Err(lost) => {
            warn!("{}", lost.sentence("The library could not be repaired"));
            return;
        }
    };
    if repaired.is_empty() {
        return;
    }
    refresh_after_library_change(ui, db, source);
    let current = source
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let model = ui.global::<LibraryModel>();
    let requested = model.get_requested_entry_id();
    if matches!(current, LibrarySource::Local) && repaired.contains(&i64::from(requested)) {
        model.invoke_select_diagram(requested);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gui::library::local::{
            import_folder_for_test,
            test_gem::{SYNTHETIC_GEM_TIERS, encode_gem},
        },
        settings::WorkerSettings,
    };
    use crate::harness_support::refuse_next_thread;
    use pleochroma_cut_core::{
        ConstraintTier, Design, PreformSpec, ScheduleMeta,
        native::{DesignExtras, design_to_string},
    };
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};
    use pleochroma_vault::model::{design_variant::NewVariant, filter::RangeFilter};
    use std::cell::Cell;

    /// A library holding the `.gem` design with a concave design file beside it, stored as a
    /// library that never ran the repair and lacks the tool rows. Returns its folder, the
    /// library file, the handle and the entry.
    fn stripped_library() -> (
        tempfile::TempDir,
        std::path::PathBuf,
        Arc<Mutex<Database>>,
        i64,
    ) {
        let folder = tempfile::tempdir().expect("a folder");
        let files = folder.path().join("files");
        std::fs::create_dir(&files).expect("the files folder");
        let text = design_to_string(&Design::concave_fixture(), None, &DesignExtras::default())
            .expect("serializes");
        std::fs::write(
            files.join("ring.gem"),
            encode_gem(SYNTHETIC_GEM_TIERS, 96, "Ring"),
        )
        .expect("write ring.gem");
        std::fs::write(files.join("ring.psdd"), text).expect("write ring.psdd");
        let path = folder.path().join("library.sqlite");
        let db = Arc::new(Mutex::new(
            Database::new(path.to_str()).expect("a library"),
        ));
        let imported = import_folder_for_test(&db, &files);
        assert_eq!(imported.len(), 1);
        rusqlite::Connection::open(&path)
            .expect("opens")
            .execute_batch(
                "DELETE FROM angle_settings WHERE tool IS NOT NULL;
                 UPDATE diagram_details SET concave_tiers = 0, concave_facets = 0;
                 CREATE TABLE IF NOT EXISTS library_repairs (name TEXT PRIMARY KEY);
                 DELETE FROM library_repairs WHERE name = 'concave_tiers_of_design_files';",
            )
            .expect("strips the concave tiers");
        (folder, path, db, imported[0])
    }

    const UUID: &str = "6f1c2b7e-0a1d-4c8e-9b21-3d5e7f9a1c4b";

    /// A new library file, with its folder.
    fn new_library() -> (tempfile::TempDir, std::path::PathBuf, Arc<Mutex<Database>>) {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("library.sqlite");
        let db = Arc::new(Mutex::new(
            Database::new(path.to_str()).expect("a library"),
        ));
        (folder, path, db)
    }

    fn save_variant(db: &Mutex<Database>, text: &str, picture: &[u8]) -> i64 {
        db.lock()
            .expect("the library")
            .save_variant(
                UUID,
                &NewVariant {
                    name: "Variant",
                    parent_variant_id: None,
                    note: None,
                    design_text: text,
                    thumbnail_png: Some(picture),
                    created_at: 1,
                },
            )
            .expect("saved")
    }

    fn design_text(design: &Design) -> String {
        design_to_string(design, None, &DesignExtras::default()).expect("serializes")
    }

    fn pixels(png: &[u8]) -> Vec<u8> {
        image::load_from_memory(png)
            .expect("a PNG")
            .to_rgba8()
            .into_raw()
    }

    #[test]
    fn a_stored_picture_without_its_grooves_is_drawn_again_once() {
        on_ui_thread(|| {
            let carved = Design::concave_fixture();
            let mut shell = carved.clone();
            shell.concave_tiers.clear();
            shell.concave_tier_ids.clear();
            let brilliant = Design::new(
                PreformSpec::block(2.0, 1.0, 2.0),
                ScheduleMeta::standard_round_brilliant(),
                ConstraintTier::standard_round_brilliant(),
            );

            let (_folder, path, db) = new_library();
            let old = variants::picture_png(&shell).expect("it draws");
            let grooved = save_variant(&db, &design_text(&carved), &old);
            let flat = save_variant(&db, &design_text(&brilliant), &[7]);
            let vault = Vault::for_test(Arc::clone(&db), path.to_str().map(str::to_owned));
            assert_eq!(redraw_variants(&vault, &draw_variant), Ok(1));
            let stored = |id: i64| {
                db.lock()
                    .expect("the library")
                    .variant_thumbnail(id)
                    .expect("reads")
            };
            let new = stored(grooved).expect("a picture");
            let wanted = variants::picture_png(&carved).expect("it draws");
            assert_eq!(pixels(&new), pixels(&wanted));
            assert_eq!(stored(flat), Some(vec![7]));

            let draws = Cell::new(0_u32);
            let counting = |_: &str| {
                draws.set(draws.get() + 1);
                None
            };
            assert_eq!(redraw_variants(&vault, &counting), Ok(0));
            assert_eq!(draws.get(), 0);

            let (_other_folder, other_path, other) = new_library();
            let damaged = save_variant(&other, "concave_tiers = damaged", &[7]);
            let vault = Vault::for_test(Arc::clone(&other), other_path.to_str().map(str::to_owned));
            assert_eq!(redraw_variants(&vault, &draw_variant), Ok(1));
            assert_eq!(
                other
                    .lock()
                    .expect("the library")
                    .variant_thumbnail(damaged)
                    .expect("reads"),
                None
            );

            assert_a_refused_job_leaves_the_repair_open();
        });
    }

    /// A job that cannot start records nothing, so the next start tries again.
    fn assert_a_refused_job_leaves_the_repair_open() {
        let (_folder, _path, db) = new_library();
        vault_desk::install(&db);
        let ui = MainWindow::new().expect("the window");
        let source = Arc::new(Mutex::new(LibrarySource::Local));
        let fault = refuse_next_thread("library-variant-pictures");
        start(&ui, &db, &source);
        assert!(fault.reached());
        let checked = db.lock().expect("the library").variant_pictures_checked();
        assert!(!checked.expect("reads"));
    }

    #[test]
    fn the_library_repairs_its_concave_designs_after_the_start() {
        on_ui_thread(|| {
            let (_folder, _path, db, id) = stripped_library();
            {
                let guard = db.lock().expect("the library");
                assert_eq!(repair(&guard), [id]);
                let table = guard
                    .get_diagram_full(id)
                    .expect("reads")
                    .expect("exists")
                    .angle_settings;
                let first_tool = table.iter().find(|row| row.tool.is_some()).expect("a tool row");
                assert_eq!(first_tool.facet, "Groove");
                let range = RangeFilter {
                    has_concave: Some(true),
                    ..RangeFilter::default()
                };
                let hits = guard
                    .search_diagrams("", None, None, &range)
                    .expect("searches");
                assert!(hits.iter().any(|hit| hit.id == id));
                assert_eq!(repair(&guard), [] as [i64; 0]);
                drop(guard);
            }
            let (_broken_folder, broken_path, broken, _) = stripped_library();
            rusqlite::Connection::open(&broken_path)
                .expect("opens")
                .execute_batch("DROP TABLE angle_settings")
                .expect("drops");
            assert_eq!(repair(&broken.lock().expect("the library")), [] as [i64; 0]);

            let shown = i32::try_from(id).expect("a small id");
            let remote = LibrarySource::Remote(WorkerSettings::default());
            for (answer, requested, from, refreshed, selects) in [
                (Ok(vec![id]), shown, LibrarySource::Local, true, vec![shown]),
                (Ok(Vec::new()), shown, LibrarySource::Local, false, vec![]),
                (Err(Lost::Panicked), shown, LibrarySource::Local, false, vec![]),
                (Ok(vec![id]), -1, LibrarySource::Local, true, vec![]),
                (Ok(vec![id]), shown, remote, true, vec![]),
            ] {
                let ui = MainWindow::new().expect("the window");
                let calls = Calls::<i32>::default();
                let model = ui.global::<LibraryModel>();
                model.on_select_diagram(calls.sink());
                model.set_requested_entry_id(requested);
                let local = matches!(from, LibrarySource::Local);
                let source = Arc::new(Mutex::new(from));
                let before = model.get_local_search_request();

                land(&ui, &db, &source, answer);

                if local {
                    assert_eq!(model.get_local_search_request() != before, refreshed);
                }
                assert_eq!(calls.take(), selects);
                assert_eq!(ui.get_toast_message().as_str(), "");
            }
        });
    }
}
