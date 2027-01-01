use super::{
    super::{
        AfterSave,
        save_finish::apply_native_receipt,
        save_worker::{NativeWriteJob, SaveDestination, SaveFailure},
    },
    SavePrepInput, WriteRequest, known_save_target, prepare_native_save,
};
use crate::gui::editor::{
    native_io::{
        catalogue::{DesignRow, design_row},
        design_paths::schedule_name_for_design_path,
        save_helpers::design_file_text,
    },
    state::EditorState,
};
use crate::publish::{FinalTarget, SHORT_WRITE_PREFIX};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{DesignExtras, design_from_str},
};
use pleochroma_vault::db::sqlite::Database;
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
};

pub(super) fn capture(
    state: &mut EditorState,
    native_path: &Path,
    db: &Arc<Mutex<Database>>,
) -> NativeWriteJob {
    let file_extras = state.file_extras_for_write();
    let prepared = prepare_native_save(SavePrepInput {
        design: state.design.clone(),
        solved: None,
        placeholder_note: None,
        db: Arc::clone(db),
        row: design_row(state),
        file_extras,
        original_asc_text: None,
        printed_proportions: None,
        history_entries: Vec::new(),
        custom_materials: Arc::default(),
    })
    .expect("prepare ordinary native save");
    NativeWriteJob {
        request: WriteRequest::new(state.document_epoch().id(), true),
        revision: state.content_revision(),
        save_point: state.session.save_point(),
        epoch: Arc::clone(state.document_epoch()),
        destination: SaveDestination::Own(native_path.to_path_buf()),
        asc_filename: schedule_name_for_design_path(native_path),
        db: Arc::clone(db),
        source_entry_id: None,
        prepared,
    }
}

#[test]
fn the_native_save_worker_covers_only_the_revision_it_put_on_disk() {
    let folder = tempfile::tempdir().expect("temporary directory");
    let directory = folder.path();
    let path = directory.join("example.psdd");
    let db_path = directory.join("vault.sqlite");
    let db = Arc::new(Mutex::new(
        Database::new(Some(db_path.to_str().expect("UTF-8 path"))).expect("temporary database"),
    ));

    let mut editor = EditorState::fresh();
    // The notes: the first save makes the design's library row, and the row's own fields
    // (the title among them) then win over the session's. The library has no column for notes.
    editor.file_extras.metadata.notes = "Original".to_string();
    let older = capture(&mut editor, &path, &db);
    editor.file_extras.metadata.notes = "New metadata".to_string();
    editor.mark_metadata_edited();
    let snapshot = editor
        .document_epoch()
        .snapshot(
            directory,
            editor.design_uuid(),
            Some("example.asc"),
            editor.content_revision(),
            None,
        )
        .expect("queue recovery");
    let text = design_file_text(
        &editor.design,
        None,
        &DesignExtras {
            metadata: Some(&editor.file_extras.metadata),
            ..DesignExtras::default()
        },
        false,
    )
    .expect("serialize autosave");
    snapshot
        .publish(snapshot.stage(&text).expect("stage newer autosave"))
        .expect("publish newer autosave");

    let mut first = older
        .run()
        .expect("write old native snapshot")
        .expect("save outcome");
    assert!(apply_native_receipt(&mut editor, &mut first));
    assert!(editor.is_dirty());
    let saved = fs::read_to_string(&path).expect("read native file");
    assert_eq!(
        design_from_str(&saved)
            .expect("open native file")
            .metadata
            .notes,
        "Original"
    );
    assert_eq!(
        fs::read_to_string(snapshot.path()).expect("read newer recovery"),
        text
    );

    let mut second = capture(&mut editor, &path, &db)
        .run()
        .expect("write current native snapshot")
        .expect("save outcome");
    assert!(apply_native_receipt(&mut editor, &mut second));
    assert!(!editor.is_dirty());
    assert!(
        !snapshot.path().exists(),
        "successful Save covers the exact recovery revision"
    );
    let saved = fs::read_to_string(&path).expect("read latest native file");
    assert_eq!(
        design_from_str(&saved)
            .expect("open native file")
            .metadata
            .notes,
        "New metadata"
    );
}

#[test]
fn late_disk_receipt_leaves_the_replacement_and_its_matching_stem_alone() {
    let folder = tempfile::tempdir().expect("temporary directory");
    let directory = folder.path();
    let old = directory.join("old/foo.psdd");
    let new = directory.join("new/foo.psdd");
    let db = Arc::new(Mutex::new(Database::new(Some(":memory:")).expect("vault")));
    let mut editor = catalogue_design();
    editor.asc_filename = Some("foo.asc".to_owned());
    editor.set_native_location(Some(old.clone()), None);
    assert_eq!(known_save_target(&editor), Some(old.clone()));
    let job = capture(&mut editor, &old, &db);
    let mut next = catalogue_design();
    next.asc_filename = Some("foo.asc".to_owned());
    next.source_entry_id = Some(777);
    next.file_extras.metadata.title = "Replacement".to_owned();
    editor.replace_wholesale(next);
    assert!(known_save_target(&editor).is_none());
    editor.set_native_location(Some(new.clone()), None);
    editor.mark_metadata_edited();
    let new_uuid = editor.design_uuid().to_owned();

    let mut receipt = job
        .run()
        .expect("old write finished")
        .expect("old disk receipt");
    assert!(!apply_native_receipt(&mut editor, &mut receipt));
    assert_eq!(known_save_target(&editor), Some(new));
    assert_eq!(editor.design_uuid(), new_uuid);
    assert_eq!(editor.source_entry_id, Some(777));
    assert_eq!(editor.file_extras.metadata.title, "Replacement");
    assert!(editor.is_dirty());
    assert!(old.is_file());
}

#[test]
fn only_the_current_guard_save_can_act_on_its_own_exact_revision() {
    let mut editor = catalogue_design();
    editor.after_save = Some(AfterSave::CloseWindow(1));
    let (a, requested_a) = editor.take_save_decision().expect("first guarded save");
    assert!(
        editor.take_save_decision().is_none(),
        "an ordinary write cannot consume A's action"
    );
    let epoch = Arc::clone(editor.document_epoch());
    let saved = editor.content_revision();
    let point = editor.session.save_point();
    assert!(editor.record_saved_revision(&epoch, 1, saved, point));
    assert!(editor.allows_save_decision(&a, requested_a, saved));

    editor
        .apply(pleochroma_cut_core::Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(5.0),
        })
        .unwrap();
    assert!(!editor.allows_save_decision(&a, requested_a, saved));
    assert!(editor.undo().unwrap().is_some());
    assert!(
        !editor.allows_save_decision(&a, requested_a, saved),
        "the revision still changed after undo"
    );
    editor.mark_metadata_edited();
    assert!(!editor.allows_save_decision(&a, requested_a, saved));
    let later = editor.content_revision();
    let point = editor.session.save_point();
    assert!(editor.record_saved_revision(&epoch, 2, later, point));
    assert!(
        !editor.allows_save_decision(&a, requested_a, saved),
        "another write cannot cover A"
    );
    editor.after_save = Some(AfterSave::CloseWindow(2));
    let (b, requested_b) = editor.take_save_decision().expect("fresh guarded save");
    assert!(!editor.allows_save_decision(&a, requested_a, later));
    assert!(editor.allows_save_decision(&b, requested_b, later));
    editor.issue_load_request();
    assert!(!editor.allows_save_decision(&b, requested_b, later));
}

/// The real native Save writer fails when its stage stops after half of
/// the design text. The previous file stays byte for byte, and neither a stage nor a backup is
/// left. Fails if the staging error is ignored and the partial file published. The same writer on
/// an unmarked name replaces the file, which reopens, and keeps the previous bytes as `.bak`.
#[test]
fn a_partly_staged_native_save_fails_and_keeps_the_previous_file() {
    const PRIOR: &[u8] = b"previous complete bytes";
    let directory = tempfile::tempdir().expect("save directory");
    let db = Arc::new(Mutex::new(Database::new(Some(":memory:")).expect("vault")));
    let mut editor = catalogue_design();
    let faulted = directory
        .path()
        .join(format!("{SHORT_WRITE_PREFIX}design.psdd"));
    fs::write(&faulted, PRIOR).expect("existing design");
    let mut job = capture(&mut editor, &faulted, &db);
    job.destination = SaveDestination::Approved(
        FinalTarget::observe(faulted.clone(), true).expect("approve the design"),
    );
    let Err(SaveFailure::Message(error)) = job.run() else {
        panic!("a partial stage fails the save");
    };
    assert!(error.contains("injected short write"), "{error}");
    assert!(error.contains(&faulted.display().to_string()), "{error}");
    assert_eq!(fs::read(&faulted).expect("old bytes"), PRIOR);
    assert_eq!(fs::read_dir(directory.path()).expect("listing").count(), 1);

    let healthy = directory.path().join("design.psdd");
    fs::write(&healthy, PRIOR).expect("existing design");
    let mut job = capture(&mut editor, &healthy, &db);
    job.destination = SaveDestination::Approved(
        FinalTarget::observe(healthy.clone(), true).expect("approve the design"),
    );
    job.run()
        .expect("the unfaulted save")
        .expect("it was written");
    let saved = fs::read_to_string(&healthy).expect("read the design");
    design_from_str(&saved).expect("the replaced file reopens");
    assert_eq!(
        fs::read(directory.path().join("design.psdd.bak")).expect("backup"),
        PRIOR
    );
}

/// The probe on the solve entry (`Design::solve_call_count`). A Save that is
/// handed the editor's solve runs no solve of its own; one without a solve runs exactly one. So
/// Save plus Export of one geometry solve it at most once.
#[test]
fn a_save_runs_at_most_one_solve_per_geometry() {
    let db = Arc::new(Mutex::new(Database::new(Some(":memory:")).expect("vault")));
    let editor = catalogue_design();
    let solved = editor
        .design
        .solve()
        .expect("the standard round brilliant solves");
    let extras = editor.file_extras_for_write();
    let input = |solved| SavePrepInput {
        design: editor.design.clone(),
        solved,
        placeholder_note: None,
        db: Arc::clone(&db),
        row: DesignRow::None,
        file_extras: extras.clone(),
        original_asc_text: None,
        printed_proportions: None,
        history_entries: Vec::new(),
        custom_materials: Arc::default(),
    };
    let before = Design::solve_call_count();
    prepare_native_save(input(Some(solved))).expect("save with the editor's solve");
    assert_eq!(
        Design::solve_call_count(),
        before,
        "the given solve is reused"
    );
    prepare_native_save(input(None)).expect("save without a solve");
    assert_eq!(
        Design::solve_call_count() - before,
        1,
        "one solve when none is given"
    );
}

/// The embedded-material round trip against a vault that holds a different material under the
/// embedded material's name, then against one whose lookup fails.
///
/// With the conflicting local material in the vault the snapshot still rebuilds (`verify`), and
/// the selection of the local material takes the embedded one away, through undo and redo. With
/// the vault's material table renamed away, the lookup for the save refuses instead of
/// silently failing.
fn check_conflicting_and_unreadable_vault(
    editor: &mut EditorState,
    db: &Arc<Mutex<Database>>,
    path: &Path,
    name: &str,
    verify: &dyn Fn(&EditorState, &Arc<Mutex<Database>>),
) {
    use crate::gui::optics::crystal_optics::{MaterialSaveFields, save_gem_material};
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_core::Edit;

    let different = GemMaterial::new_custom(name, 1.91, 0.03, 0.0, [0.0; 3]);
    save_gem_material(
        &db.lock().expect("vault"),
        &different,
        &MaterialSaveFields {
            ri: 1.91,
            dispersion: 0.03,
            ..MaterialSaveFields::default()
        },
    )
    .expect("same-named local material");
    verify(editor, db);
    let mut local = editor.design.material.clone();
    local.name = Some(name.to_owned());
    editor
        .apply(Edit::SetMaterial {
            material: Box::new(local),
        })
        .expect("select local");
    assert!(
        editor
            .file_extras
            .embedded_material_for(&editor.design)
            .is_none()
    );
    assert!(editor.undo().expect("undo local selection").is_some());
    verify(editor, db);
    assert!(editor.redo().expect("redo local selection").is_some());
    assert!(
        editor
            .file_extras
            .embedded_material_for(&editor.design)
            .is_none()
    );
    let fault = rusqlite::Connection::open(path).expect("fault connection");
    pleochroma_vault::db::sqlite::register_sql_functions(&fault).expect("the functions");
    fault
        .execute_batch("ALTER TABLE custom_gem_materials RENAME TO inaccessible_materials")
        .expect("force a lookup error");
    let error = super::super::save_helpers::custom_material_snapshot_for_save(
        &editor.design,
        &editor.file_extras,
        db,
    )
    .expect_err("a local lookup cannot silently fail");
    assert!(error.contains("could not be read"));
}

#[test]
fn embedded_optics_round_trip_with_an_empty_conflicting_or_unreadable_vault() {
    use crate::gui::editor::state::EmbeddedMaterial;
    use pleochroma_cut_core::{
        material::{PatternAxis, TemplateId, encode_pattern, pattern::template},
        native::CustomMaterialSnapshot,
    };

    let folder = tempfile::tempdir().expect("test directory");
    let path = folder.path().join("sources.sqlite");
    let db = Arc::new(Mutex::new(
        Database::new(Some(path.to_str().expect("UTF-8 path"))).expect("vault"),
    ));
    let name = "Shared Material";
    let alias = "Shared Material (from design file)";
    let mut pattern = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    for (n, position) in (0u16..).zip(pattern.unsolved_colors()) {
        assert!(pattern.set_color_bands(
            position,
            vec![[40.0f32.mul_add(f32::from(n), 450.0), 30.0, 0.5]]
        ));
    }
    let pattern = encode_pattern(&pattern).expect("pattern text");
    let concepts = [None, Some(pattern)];

    for (index, pattern) in concepts.into_iter().enumerate() {
        let snapshot = CustomMaterialSnapshot::new(1.62, 0.017, 0.0, None, "Cubic", "Isotropic")
            .with_pattern(pattern);
        let mut editor = catalogue_design();
        editor.design.material.name = Some(alias.to_owned());
        editor.file_extras = editor
            .file_extras
            .with_embedded_material(Some(EmbeddedMaterial {
                selection_name: alias.to_owned(),
                native_name: name.to_owned(),
                snapshot: Arc::new(snapshot.clone()),
            }));
        let verify = |state: &EditorState, profile: &Arc<Mutex<Database>>| {
            let custom =
                pleochroma_editor::embedded_material::embedded_optics(alias, &snapshot, None)
                    .expect("rebuild optics");
            let prepared = prepare_native_save(SavePrepInput {
                design: state.design.clone(),
                solved: None,
                placeholder_note: None,
                db: Arc::clone(profile),
                row: DesignRow::None,
                file_extras: state.file_extras_for_write(),
                original_asc_text: None,
                printed_proportions: None,
                history_entries: Vec::new(),
                custom_materials: Arc::new(vec![custom]),
            })
            .expect("embedded snapshot can be prepared");
            let reopened = design_from_str(&prepared.design_text).expect("reopen without a vault");
            assert_eq!(reopened.design.material.name.as_deref(), Some(name));
            assert_eq!(reopened.restorable_custom_material, Some(snapshot.clone()));
            assert!(!prepared.asc.asc_text.contains(alias));
        };
        let empty = Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("empty vault"),
        ));
        verify(&editor, &empty);
        if index == 0 {
            check_conflicting_and_unreadable_vault(&mut editor, &db, &path, name, &verify);
        } else {
            verify(&editor, &db);
        }
    }
}

pub(super) fn catalogue_design() -> EditorState {
    let mut editor = EditorState::fresh();
    editor.design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    editor
}

