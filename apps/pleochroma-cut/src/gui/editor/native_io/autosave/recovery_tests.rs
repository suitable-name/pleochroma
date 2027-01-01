use super::find_all_leftover_autosaves;
use crate::{
    gui::editor::{
        native_io::{
            catalogue::{CatalogueSource, DesignRow, design_row},
            design_paths::{
                is_autosave_design_path, schedule_name_for_design_path,
                versioned_autosave_file_name,
            },
            recovery::{RecoveryFile, RecoveryWrite, Removal},
            recovery_cleanup,
            save_helpers::design_file_text,
        },
        state::{EditorState, fresh_design_uuid},
    },
    gui::library::own_writes,
    live_marker::LiveMarker,
};
use pleochroma_cut_core::native::{DesignExtras, design_from_str};
use pleochroma_cut_test_support::markdown::Page;
use pleochroma_vault::db::sqlite::{CustomMaterialParams, Database};
use std::{fs, path::Path, sync::Arc};

pub(super) fn recovery(state: &EditorState, directory: &Path) -> RecoveryWrite {
    state
        .document_epoch()
        .snapshot(
            directory,
            state.design_uuid(),
            Some("same.stem.asc"),
            state.content_revision(),
            None,
        )
        .expect("start autosave")
}

pub(super) fn encode(state: &EditorState) -> String {
    let extras = state.file_extras_for_write();
    design_file_text(
        &state.design,
        None,
        &DesignExtras {
            metadata: Some(&extras.metadata),
            attachments: &extras.attachments,
            ..DesignExtras::default()
        },
        false,
    )
    .expect("serialize a current design")
}

/// The entries of `directory` without the markers of running owners.
fn snapshot_entries(directory: &Path) -> usize {
    fs::read_dir(directory)
        .expect("list outputs")
        .flatten()
        .filter(|entry| entry.path().extension().is_none_or(|end| end != "lock"))
        .count()
}

/// The name of a recovery snapshot carries what chapter 11 says it carries.
#[test]
fn the_recovery_name_carries_the_id_the_session_and_the_revision() {
    let editor = EditorState::fresh();
    let id = editor.design_uuid();
    let epoch = editor.document_epoch().id();
    let at = editor.content_revision();
    for (edition, materials) in [(0, ""), (3, "-3")] {
        let name = versioned_autosave_file_name(Some("round.asc"), id, epoch, at, edition);
        let wanted = format!(
            "recovery-round.{id}.{epoch}.{}.{}{materials}.autosave.psdd",
            at.geometry, at.metadata
        );
        assert_eq!(name, wanted);
        assert!(is_autosave_design_path(Path::new(&name)), "{name}");
    }
    let unnamed = versioned_autosave_file_name(None, id, epoch, at, 0);
    assert!(unnamed.starts_with("recovery-untitled."), "{unnamed}");
    let chapter = Page::topic("11-saving-and-file-formats");
    assert!(
        chapter.contains(
            "whose name carries the design's id, its session and its revision"
        )
    );
}

#[test]
fn a_design_is_saved_exported_and_snapshotted_where_hard_links_are_refused() {
    let directory = tempfile::tempdir().expect("recovery directory");
    let links = pleochroma_net::atomic_write::refuse_hard_links_in(directory.path());
    let editor = EditorState::fresh();
    let write = recovery(&editor, directory.path());
    write.publish(write.stage("text").expect("stage")).expect("publish");
    assert_eq!(fs::read_to_string(write.path()).expect("read snapshot"), "text");
    assert!(links.refused() > 0);
    assert_eq!(snapshot_entries(directory.path()), 1);
    editor.document_epoch().cover(editor.content_revision());
    assert!(!write.path().exists());
}

/// A newer snapshot takes the place of the older one; a file that is no longer the older
/// snapshot stays.
#[test]
fn a_newer_snapshot_takes_the_place_of_the_older_one() {
    let folder = tempfile::tempdir().expect("recovery directory");
    let directory = folder.path();
    let mut editor = EditorState::fresh();
    editor.file_extras.metadata.title = "One".to_owned();
    let older = recovery(&editor, directory);
    older
        .publish(older.stage(&encode(&editor)).expect("stage"))
        .expect("publish");

    editor.mark_metadata_edited();
    editor.file_extras.metadata.title = "Two".to_owned();
    let newer = recovery(&editor, directory);
    newer
        .publish(newer.stage(&encode(&editor)).expect("stage"))
        .expect("publish");
    assert_ne!(older.path(), newer.path());
    assert!(!older.path().exists());
    assert_eq!(snapshot_entries(directory), 1);
    let text = fs::read_to_string(newer.path()).expect("read snapshot");
    let loaded = design_from_str(&text).expect("opens as a design file");
    assert_eq!(loaded.metadata.title, "Two");

    fs::write(newer.path(), "a file of somebody else").expect("replace by hand");
    editor.mark_metadata_edited();
    let third = recovery(&editor, directory);
    third
        .publish(third.stage(&encode(&editor)).expect("stage"))
        .expect("publish");
    assert_eq!(
        fs::read_to_string(newer.path()).expect("the foreign file stays"),
        "a file of somebody else"
    );
    assert!(third.path().is_file());
    assert_eq!(snapshot_entries(directory), 2);
}

#[test]
fn a_covered_revision_is_never_published() {
    let directory = tempfile::tempdir().expect("recovery directory");
    let editor = EditorState::fresh();
    let write = recovery(&editor, directory.path());
    let staged = write.stage("covered").expect("stage");
    editor.document_epoch().cover(editor.content_revision());
    write.publish(staged).expect("covered publication is discarded");
    assert_eq!(fs::read_dir(directory.path()).expect("list outputs").count(), 0);
}

#[test]
fn an_undurable_snapshot_keeps_the_previous_recovery_on_disk() {
    let directory = tempfile::tempdir().expect("recovery directory");
    let mut editor = EditorState::fresh();
    let older = recovery(&editor, directory.path());
    older.publish(older.stage("one").expect("stage")).expect("publish");

    editor.mark_metadata_edited();
    let second = recovery(&editor, directory.path());
    second.publish(second.stage("two").expect("stage")).expect("publish");
    assert!(!older.path().exists());

    editor.mark_metadata_edited();
    let third = recovery(&editor, directory.path());
    let stage = third.stage("three").expect("stage").unsynced();
    third.publish(stage).expect("publish");
    assert_eq!(fs::read_to_string(second.path()).expect("older snapshot stays"), "two");
    assert_eq!(fs::read_to_string(third.path()).expect("unsynced snapshot is visible"), "three");
    assert_eq!(snapshot_entries(directory.path()), 2);
}

/// For the autosave, a covered and a replaced snapshot are one case: nothing of this document
/// is left to remove.
#[test]
fn remove_if_unchanged_keeps_its_answer_for_the_autosave() {
    let folder = tempfile::tempdir().expect("recovery directory");
    let directory = folder.path();
    let path = directory.join("recovery-round.d1.e1.1.0.autosave.psdd");
    let observed = || {
        fs::write(&path, "x").expect("write the snapshot");
        RecoveryFile::observe(path.clone()).expect("observe the snapshot")
    };

    assert!(observed().remove_if_unchanged());
    assert!(!path.exists());

    let replaced = observed();
    fs::write(&path, "other text").expect("replace the snapshot");
    assert!(replaced.remove_if_unchanged());
    assert_eq!(fs::read_to_string(&path).expect("kept"), "other text");

    let gone = observed();
    fs::remove_file(&path).expect("remove the snapshot");
    assert!(gone.remove_if_unchanged());

    let covered_by_a_folder = observed();
    fs::remove_file(&path).expect("remove the snapshot");
    fs::create_dir(&path).expect("a folder in its place");
    assert!(!covered_by_a_folder.remove_if_unchanged());
    assert!(path.is_dir());
}

#[test]
fn a_removal_says_whether_the_file_is_gone() {
    let folder = tempfile::tempdir().expect("recovery directory");
    let directory = folder.path();
    // Only a name with real ids tells who owns the file.
    let epoch = fresh_design_uuid();
    let path = directory.join(format!(
        "recovery-round.{}.{epoch}.1.0.autosave.psdd",
        fresh_design_uuid()
    ));
    let observed = || {
        fs::write(&path, "x").expect("write the snapshot");
        RecoveryFile::observe(path.clone()).expect("observe the snapshot")
    };
    assert_eq!(observed().remove_abandoned(), Removal::Gone);
    assert!(!path.exists());
    let replaced = observed();
    fs::write(&path, "other text").expect("replace the snapshot");
    assert_eq!(replaced.remove_abandoned(), Removal::Changed);
    assert_eq!(fs::read_to_string(&path).expect("kept"), "other text");
    let gone = observed();
    fs::remove_file(&path).expect("remove the snapshot");
    assert_eq!(gone.remove_abandoned(), Removal::Gone);
    let held = observed();
    let owner = LiveMarker::hold(directory, &epoch).expect("hold the marker");
    assert_eq!(held.remove_abandoned(), Removal::InUse);
    assert!(path.exists());
    drop(owner);
    assert_eq!(held.remove_abandoned(), Removal::Gone);
    let covered = observed();
    fs::remove_file(&path).expect("remove the snapshot");
    fs::create_dir(&path).expect("a folder in its place");
    assert!(matches!(covered.remove_abandoned(), Removal::Failed(text) if !text.is_empty()));
    assert!(path.is_dir());
}

#[test]
fn a_newer_metadata_autosave_survives_an_older_save_and_is_recoverable() {
    let folder = tempfile::tempdir().expect("recovery directory");
    let directory = folder.path();
    let mut editor = EditorState::fresh();
    let epoch = Arc::clone(editor.document_epoch());
    let saved = editor.content_revision();
    let save_point = editor.session.save_point();
    let older = recovery(&editor, directory);
    let late_stage = older.stage(&encode(&editor)).expect("stage older snapshot");

    editor.file_extras.metadata.title = "Edited after Save began".to_string();
    editor.mark_metadata_edited();
    let newer = recovery(&editor, directory);
    newer
        .publish(newer.stage(&encode(&editor)).expect("stage newer snapshot"))
        .expect("publish newer snapshot");
    epoch.cover(saved);
    assert!(editor.record_saved_revision(&epoch, 1, saved, save_point));
    assert!(
        editor.is_dirty(),
        "the metadata changed after the saved revision"
    );
    assert_eq!(editor.content_revision().geometry, saved.geometry);
    older
        .publish(late_stage)
        .expect("late covered write is harmless");
    assert!(!older.path().exists());

    // Discovery and native decode have no dependency on the previous window's memory.
    let newer_path = newer.path().to_path_buf();
    drop((older, newer, epoch, editor));
    assert_eq!(
        find_all_leftover_autosaves(directory).as_slice(),
        std::slice::from_ref(&newer_path)
    );
    assert_eq!(schedule_name_for_design_path(&newer_path), "same.stem.asc");
    let file = fs::read_to_string(newer_path).expect("read restart snapshot");
    let restored = design_from_str(&file).expect("recover on restart");
    assert_eq!(restored.metadata.title, "Edited after Save began");
}

#[test]
fn a_serialization_failure_keeps_the_last_readable_recovery() {
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
    use pleochroma_vault::db::sqlite::Database;
    use std::sync::Mutex;

    let folder = tempfile::tempdir().expect("recovery directory");
    let directory = folder.path();
    let mut editor = EditorState::fresh();
    editor.design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let db = Arc::new(Mutex::new(Database::new(Some(":memory:")).expect("vault")));
    let encode = |state: &EditorState| {
        super::encode_autosave_design(
            state.design.clone(),
            None,
            &[],
            &state.file_extras_for_write(),
            &DesignRow::None,
            &db,
        )
    };
    let prior = recovery(&editor, directory);
    let valid = encode(&editor).expect("serializable snapshot");
    prior
        .publish(prior.stage(&valid).expect("stage recovery"))
        .expect("save recovery");
    editor.mark_metadata_edited();
    editor.design.tiers[0].angle_deg = f64::NAN;
    let failed = recovery(&editor, directory);
    let error = encode(&editor)
        .and_then(|text| failed.publish(failed.stage(&text)?))
        .expect_err("invalid tier is not serialized");
    assert_ne!(error.len(), 0);
    assert!(!failed.path().exists());
    assert_eq!(
        fs::read_to_string(prior.path()).expect("previous bytes"),
        valid
    );
    drop((prior, failed));
}

/// A library file in `folder` with one saved round brilliant: the library, the id of its row
/// and the row as an editor that loaded it holds it.
fn library_with_a_design(folder: &Path) -> (Arc<std::sync::Mutex<Database>>, i64, DesignRow) {
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta, catalogue_asc};
    use pleochroma_vault::local::{LOCAL_SOURCE_ID, import_asc, supplied_fields};

    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let asc_text = catalogue_asc(&design, None, None).expect("an asc").asc_text;
    let design_text =
        design_file_text(&design, None, &DesignExtras::default(), false).expect("a design file");
    let imported = import_asc(
        "round.asc",
        &asc_text,
        Some(("round.psdd", design_text.as_bytes())),
    )
    .expect("the design imports");
    let db = Database::new(folder.join("vault.sqlite").to_str()).expect("vault");
    let id = db
        .save_design_with_extras(
            &imported.entry,
            &imported.detail,
            &imported.extras,
            supplied_fields(&imported.entry, &imported.detail),
            LOCAL_SOURCE_ID,
        )
        .expect("the design saves");
    let source = CatalogueSource::capture(&db, id)
        .expect("the row reads")
        .expect("the row is there");
    (Arc::new(std::sync::Mutex::new(db)), id, DesignRow::Bound(source))
}

/// The thread that ran the encoding, its outcome and the snapshot's path.
type Landed = (std::thread::ThreadId, Result<(), String>, std::path::PathBuf);

/// Hands the autosave of `editor` to its worker, as a tick does.
fn start_autosave(
    editor: &EditorState,
    row: &DesignRow,
    db: &Arc<std::sync::Mutex<Database>>,
    folder: &Path,
) -> (std::thread::JoinHandle<()>, std::sync::mpsc::Receiver<Landed>) {
    use super::{AutosaveJob, spawn_autosave_write};

    let job = AutosaveJob {
        design: editor.design.clone(),
        printed_proportions: None,
        history_entries: Vec::new(),
        file_extras: editor.file_extras_for_write(),
        row: row.clone(),
        db: Arc::clone(db),
        snapshot: recovery(editor, folder),
    };
    let (done, outcome) = std::sync::mpsc::channel();
    let start = |work: Box<dyn FnOnce() + Send>| {
        crate::gui::thread_start::start_thread("autosave-write", work)
    };
    let worker = spawn_autosave_write(job, start, move |result, path| {
        done.send((std::thread::current().id(), result, path))
            .expect("report the outcome");
    })
    .expect("the autosave thread starts");
    (worker, outcome)
}

/// The tags in the snapshot at `path`.
fn snapshot_tags(path: &Path) -> Vec<String> {
    let text = fs::read_to_string(path).expect("read snapshot");
    design_from_str(&text).expect("opens as a design file").metadata.tags
}

/// The encoding runs on another thread than the tick, reads the library there and waits for it
/// there.
#[test]
fn the_autosave_encoding_reads_the_vault_on_its_worker() {
    let folder = tempfile::tempdir().expect("recovery directory");
    let directory = folder.path();
    let (db, id, row) = library_with_a_design(directory);
    let mut editor = EditorState::fresh();

    // With the library free first: an encoding on this thread would hang below.
    let (worker, outcome) = start_autosave(&editor, &row, &db, directory);
    let (thread, result, path) = outcome.recv().expect("the worker finished");
    assert_ne!(thread, std::thread::current().id());
    result.expect("the snapshot is written");
    assert_eq!(snapshot_tags(&path), [] as [String; 0]);
    worker.join().expect("worker joined");

    editor.mark_metadata_edited();
    let guard = db.lock().expect("hold the library");
    let (worker, outcome) = start_autosave(&editor, &row, &db, directory);
    own_writes::keeping_design(&guard, &[id], || guard.add_tag_to_entry(id, "Late"))
        .expect("the tag is added");
    drop(guard);
    let (_, result, path) = outcome.recv().expect("the worker finished");
    result.expect("the snapshot is written once the library is free");
    assert_eq!(snapshot_tags(&path), ["Late"]);
    worker.join().expect("worker joined");
}

/// A refused autosave thread is an error, not a panic; nothing is written and the revision is
/// free for the next tick. Fails if the refused job stays registered as pending, or if the
/// refusal is swallowed.
#[test]
fn a_refused_autosave_thread_frees_the_revision_for_the_next_tick() {
    use super::{AutosaveJob, spawn_autosave_write};
    use pleochroma_vault::db::sqlite::Database;
    use std::sync::Mutex;

    let folder = tempfile::tempdir().expect("recovery directory");
    let directory = folder.path();
    let editor = EditorState::fresh();
    let db = Arc::new(Mutex::new(Database::new(Some(":memory:")).expect("vault")));
    let snapshot = recovery(&editor, directory);
    let path = snapshot.path().to_path_buf();
    let job = AutosaveJob {
        design: editor.design.clone(),
        printed_proportions: None,
        history_entries: Vec::new(),
        file_extras: editor.file_extras_for_write(),
        row: DesignRow::None,
        db,
        snapshot,
    };
    let refused = spawn_autosave_write(
        job,
        |_| Err(std::io::Error::other("no thread")),
        |_, _| panic!("a refused job never runs"),
    );
    assert!(refused.is_err());
    assert!(!path.exists());
    // The same revision can be taken again.
    drop(recovery(&editor, directory));
}

#[test]
fn different_documents_and_windows_keep_independent_recoveries_with_the_same_stem() {
    let folder = tempfile::tempdir().expect("recovery directory");
    let directory = folder.path();
    let mut editor = EditorState::fresh();
    let a_epoch = Arc::clone(editor.document_epoch());
    let a_revision = editor.content_revision();
    let a_save_point = editor.session.save_point();
    let a = recovery(&editor, directory);
    a.publish(a.stage(&encode(&editor)).expect("stage A"))
        .expect("publish A");
    let a_path = a.path().to_path_buf();
    drop(a);

    // Refused, so that the removal runs here and not beside the lines below.
    let fault = crate::harness_support::refuse_next_thread("recovery-cleanup");
    editor.replace_wholesale(EditorState::fresh());
    assert!(fault.reached());
    recovery_cleanup::run_waiting(None);
    assert!(!a_path.exists(), "the replaced document takes its snapshot along");
    let b = recovery(&editor, directory);
    b.publish(b.stage(&encode(&editor)).expect("stage B"))
        .expect("publish B");
    let mut window = EditorState::fresh();
    window.file_extras.metadata.id = editor.design_uuid().to_string();
    let c = recovery(&window, directory);
    c.publish(c.stage(&encode(&window)).expect("stage C"))
        .expect("publish C");
    assert!(!editor.record_saved_revision(&a_epoch, 1, a_revision, a_save_point));
    assert_ne!(window.document_epoch().id(), editor.document_epoch().id());
    assert_eq!(window.design_uuid(), editor.design_uuid());

    let legacy = directory.join("same.stem.autosave.psdd");
    fs::write(&legacy, encode(&editor)).expect("old-format filename");
    a_epoch.cover(a_revision);
    assert!(!a_path.exists());
    let survivors = find_all_leftover_autosaves(directory);
    assert_eq!(survivors.len(), 3);
    for expected in [b.path(), c.path(), &legacy] {
        assert!(survivors.iter().any(|path| path == expected));
    }
    crate::gui::window_local::release_all();
}

/// The recovery file takes nothing from a library row that holds something else now.
#[test]
fn an_autosave_ignores_a_replaced_row() {
    use std::sync::Mutex;

    let folder = tempfile::tempdir().expect("library directory");
    let path = folder.path().join("vault.sqlite");
    let db = Arc::new(Mutex::new(Database::new(path.to_str()).expect("vault")));
    let editor = crate::gui::editor::native_io::save::replaced_row(&path, &db);
    let text = super::encode_autosave_design(
        editor.design.clone(),
        None,
        &[],
        &editor.file_extras_for_write(),
        &design_row(&editor),
        &db,
    )
    .expect("encode");
    let loaded = design_from_str(&text).expect("opens as a design file");
    assert_eq!(loaded.metadata.title, "Mine");
}

/// The shipped encoder and the shipped writer give a file that opens as the same design.
#[test]
fn a_snapshot_written_like_a_tick_opens_as_the_same_design() {
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
    use std::sync::Mutex;

    let folder = tempfile::tempdir().expect("recovery directory");
    let mut editor = EditorState::fresh();
    editor.design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let db = Arc::new(Mutex::new(Database::new(Some(":memory:")).expect("vault")));
    let text = super::encode_autosave_design(
        editor.design.clone(),
        None,
        &[],
        &editor.file_extras_for_write(),
        &DesignRow::None,
        &db,
    )
    .expect("encode");
    let snapshot = recovery(&editor, folder.path());
    snapshot
        .publish(snapshot.stage(&text).expect("stage"))
        .expect("publish");

    let file = fs::read_to_string(snapshot.path()).expect("read snapshot");
    let loaded = design_from_str(&file).expect("opens as a design file");
    assert_eq!(loaded.design.tiers.len(), editor.design.tiers.len());
    for (read, written) in loaded.design.tiers.iter().zip(&editor.design.tiers) {
        assert_eq!(read.name, written.name);
        assert_eq!(read.angle_deg.to_bits(), written.angle_deg.to_bits());
        assert_eq!(read.indices, written.indices);
    }
    assert!(!loaded.draft);
    assert_eq!(loaded.metadata.id, editor.design_uuid());
    assert_eq!(find_all_leftover_autosaves(folder.path()).len(), 1);
}

/// Fails when a material stored without a design edit leaves the recovery file holding the
/// data from before.
#[test]
fn a_stored_material_writes_the_recovery_file_again() {
    let folder = tempfile::tempdir().expect("recovery directory");
    let directory = folder.path();
    let vault = Database::new(Some(":memory:")).expect("an in-memory library");
    let editor = EditorState::fresh();
    let take = || {
        editor.document_epoch().snapshot(
            directory,
            editor.design_uuid(),
            Some("same.stem.asc"),
            editor.content_revision(),
            vault.materials_revision().ok(),
        )
    };
    let first = take().expect("the first snapshot");
    first
        .publish(first.stage("before").expect("stage"))
        .expect("publish");
    drop(first);
    assert!(take().is_none(), "nothing changed");

    vault
        .save_custom_material(&CustomMaterialParams {
            name: "Stored Later",
            refractive_index: 1.6,
            dispersion: 0.014,
            birefringence: 0.0,
            absorption_rgb: [0.0; 3],
            crystal_system: None,
            optical_character: None,
            biaxial_delta_beta_alpha: None,
            per_axis_dispersion_json: None,
            specific_gravity: None,
            color_recipe_json: None,
            dispersion_model_json: None,
            absorption_bands_json: None,
            c_axis_tilt_deg: None,
            c_axis_azimuth_deg: None,
            c_axis_second_azimuth_deg: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: None,
        })
        .expect("the material saves");
    let second = take().expect("a stored material is a new snapshot");
    second
        .publish(second.stage("after").expect("stage"))
        .expect("publish");
    assert_eq!(fs::read_to_string(second.path()).expect("read"), "after");
    assert_eq!(
        schedule_name_for_design_path(second.path()),
        "same.stem.asc"
    );
}

#[test]
fn imported_recovery_names_are_single_components_with_room_for_staging() {
    use crate::gui::editor::native_io::design_paths::versioned_autosave_file_name;

    let editor = EditorState::fresh();
    let id = editor.design_uuid();
    let epoch = editor.document_epoch().id();
    let long = format!("{}.asc", "ä".repeat(200));
    for raw in [
        "/",
        "..",
        "C:\\",
        "../folder/normal.asc",
        "folder\\other.asc",
        "CON.asc",
        &long,
    ] {
        let name = versioned_autosave_file_name(Some(raw), id, epoch, editor.content_revision(), 0);
        assert!(!name.contains(['/', '\\', ':']), "{name}");
        let path = Path::new(&name);
        assert_eq!(path.components().count(), 1);
        assert!(name.starts_with("recovery-"));
        assert!(name.len() <= 255);
    }
}

#[test]
fn covered_recovery_does_not_remove_a_replacement_or_clobber_an_occupied_revision() {
    let folder = tempfile::tempdir().expect("recovery directory");
    let directory = folder.path();
    let editor = EditorState::fresh();
    let snapshot = recovery(&editor, directory);
    let staged = snapshot.stage(&encode(&editor)).expect("stage");
    fs::write(snapshot.path(), "other file").expect("occupy destination");
    assert!(snapshot.publish(staged).is_err());
    assert_eq!(
        fs::read_to_string(snapshot.path()).expect("read other file"),
        "other file"
    );

    fs::remove_file(snapshot.path()).expect("free destination");
    snapshot
        .publish(snapshot.stage(&encode(&editor)).expect("restage"))
        .expect("publish original");
    let replacement = directory.join("replacement.psdd");
    fs::write(&replacement, "the replacement").expect("write replacement");
    fs::rename(replacement, snapshot.path()).expect("replace");
    editor.document_epoch().cover(editor.content_revision());
    assert_eq!(
        fs::read_to_string(snapshot.path()).expect("read replacement"),
        "the replacement"
    );
}
