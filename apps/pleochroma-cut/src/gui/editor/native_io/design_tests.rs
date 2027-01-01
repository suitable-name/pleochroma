//! Tests of the `.psdd` design file's wiring in the editor: its file names, the autosave
//! naming, routing a file by content, the newer-version message and the atomic write.

use super::{
    autosave::encode_autosave_design,
    catalogue::{CatalogueSource, CatalogueWriteBack, DesignRow, write_back_to_catalogue},
    design_paths::{
        design_file_name_for, design_stem_of_path, ensure_design_extension, ensure_extension,
        epoch_id_of_snapshot, is_autosave_design_path, is_autosave_file_name,
        schedule_name_for_design_path, versioned_autosave_file_name,
    },
    open_picker::design_open_error_message,
    save_helpers::design_file_text,
    save_worker::{SavePrepInput, prepare_native_save},
};
use crate::{
    gui::editor::state::{DesignFileExtras, EditorState},
    publish::{FinalTarget, stage_bytes},
};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::AbsorptionUnit,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    material::VariantChoice,
    native::{DesignExtras, design_from_str},
};
use pleochroma_formats::native::design::{FileKind, detect_kind, is_design_path, is_uuid};
use pleochroma_vault::db::sqlite::Database;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

fn round_brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The design's recorded name, the name offered for saving and the file recorded for a
/// design opened from a file all agree on one stem.
#[test]
fn design_file_names_follow_the_designs_recorded_name() {
    assert_eq!(design_file_name_for("round.asc"), "round.psdd");
    assert_eq!(
        design_file_name_for("edited_design.asc"),
        "edited_design.psdd"
    );
    assert_eq!(design_file_name_for("no_extension"), "no_extension.psdd");

    let path = Path::new("designs/round.psdd");
    assert_eq!(schedule_name_for_design_path(path), "round.asc");
}

#[test]
fn a_save_name_without_the_extension_gets_it() {
    assert_eq!(
        ensure_design_extension(PathBuf::from("d/round")),
        PathBuf::from("d/round.psdd")
    );
    assert_eq!(
        ensure_design_extension(PathBuf::from("d/round.psdd")),
        PathBuf::from("d/round.psdd")
    );
    assert_eq!(
        ensure_design_extension(PathBuf::from("d/round.PSDD")),
        PathBuf::from("d/round.PSDD")
    );
    assert_eq!(
        ensure_design_extension(PathBuf::from("d/round.v2")),
        PathBuf::from("d/round.v2.psdd")
    );
}

#[test]
fn a_dot_in_a_typed_name_is_kept() {
    for (typed, extension, written) in [
        ("d/ring v1.5", "asc", "d/ring v1.5.asc"),
        ("d/ring v1.5", "gcs", "d/ring v1.5.gcs"),
        ("d/ring v1.5", "png", "d/ring v1.5.png"),
        ("d/ring.asc", "asc", "d/ring.asc"),
        ("d/ring.ASC", "asc", "d/ring.ASC"),
        ("d/ring.asc", "gcs", "d/ring.asc.gcs"),
        ("d/ring", "pdf", "d/ring.pdf"),
        ("d/.asc", "asc", "d/.asc.asc"),
    ] {
        assert_eq!(
            ensure_extension(PathBuf::from(typed), extension),
            PathBuf::from(written),
            "{typed} {extension}"
        );
    }
    let nameless = ensure_extension(PathBuf::from("/"), "asc");
    assert_eq!(nameless.file_name(), Some(std::ffi::OsStr::new("design.asc")));
}

/// A recovery name without ids, as older files have it, is still found and leads back to the
/// design's name.
#[test]
fn a_recovery_name_without_ids_is_still_found() {
    for (name, snapshot) in [
        ("settings/round.autosave.psdd", true),
        ("round.AUTOSAVE.PSDD", true),
        ("round.psdd", false),
        ("autosave.psdd", false),
    ] {
        assert_eq!(is_autosave_design_path(Path::new(name)), snapshot, "{name}");
        assert_eq!(is_autosave_file_name(name), snapshot, "{name}");
    }
    let path = Path::new("settings/round.autosave.psdd");
    assert!(is_design_path(path));
    assert_eq!(design_stem_of_path(path).as_deref(), Some("round"));
    assert_eq!(schedule_name_for_design_path(path), "round.asc");
    assert_eq!(epoch_id_of_snapshot(path), None);
}

/// The epoch id is read out of a snapshot's name, and only out of one that has both ids.
#[test]
fn the_owner_is_read_out_of_the_snapshots_name() {
    let editor = EditorState::fresh();
    let id = editor.design_uuid();
    let epoch = editor.document_epoch().id();
    let revision = editor.content_revision();
    for edition in [0, 3] {
        let name = versioned_autosave_file_name(Some("a.b.asc"), id, epoch, revision, edition);
        assert_eq!(epoch_id_of_snapshot(Path::new(&name)), Some(epoch), "{name}");
        assert_eq!(
            design_stem_of_path(Path::new(&name)).as_deref(),
            Some("a.b")
        );
    }
    assert_eq!(
        design_stem_of_path(Path::new("round.autosave.psdd")).as_deref(),
        Some("round")
    );
    for name in [
        "round.autosave.psdd".to_owned(),
        "recovery-x.not-a-uuid.y.1.1.autosave.psdd".to_owned(),
        format!("recovery-x.{id}.{epoch}.one.1.autosave.psdd"),
        "round.psdd".to_owned(),
    ] {
        assert_eq!(epoch_id_of_snapshot(Path::new(&name)), None, "{name}");
    }
}

/// The first Save keeps the newborn UUID. Once the resulting library row is bound,
/// autosave adopts its title and keeps that same UUID and creation stamp.
#[test]
fn the_first_save_and_bound_autosave_keep_the_newborn_design_id() {
    const TITLE: &str = "Round Brilliant at the Bench";
    const NATIVE_NAME: &str = "first_save.psdd";

    let folder = tempfile::tempdir().expect("temporary vault folder");
    let path = folder.path().join("vault.sqlite");
    let db = Arc::new(Mutex::new(
        Database::new(Some(path.to_str().expect("UTF-8 vault path"))).expect("open the vault"),
    ));
    let mut design = round_brilliant();
    design.meta.headers = vec![TITLE.to_owned()];
    let editor = EditorState::opened(design);
    let newborn_id = editor.design_uuid();
    assert!(is_uuid(newborn_id), "the opened design already owns a UUID");

    let prepared = prepare_native_save(SavePrepInput {
        design: editor.design.clone(),
        solved: None,
        placeholder_note: None,
        db: Arc::clone(&db),
        row: DesignRow::None,
        file_extras: editor.file_extras_for_write(),
        original_asc_text: None,
        printed_proportions: None,
        history_entries: Vec::new(),
        custom_materials: Arc::default(),
    })
    .expect("prepare the first Save");
    let saved = design_from_str(&prepared.design_text).expect("decode the first Save");
    assert_eq!(saved.metadata.id, newborn_id);
    assert_eq!(saved.metadata.title, "");

    let (entry, outcome) = write_back_to_catalogue(
        &db,
        None,
        "first_save.asc",
        &prepared.asc.asc_text,
        NATIVE_NAME,
        &prepared.design_text,
    )
    .expect("the first Save creates a library row");
    assert!(matches!(outcome, CatalogueWriteBack::NewRow));
    let vault = db.lock().expect("vault lock");
    let source = CatalogueSource::capture(&vault, entry)
        .expect("read the new source")
        .expect("the new row is bound");
    let row = vault
        .get_diagram_with_design_files(entry)
        .expect("read the new row")
        .expect("the new row exists");
    drop(vault);
    assert_eq!(row.title, TITLE);
    let attached = row
        .attached_files
        .iter()
        .find(|file| file.name == NATIVE_NAME)
        .expect("the library row holds the native save");
    assert_eq!(attached.content.as_slice(), prepared.design_text.as_bytes());

    let recovery_text = encode_autosave_design(
        editor.design.clone(),
        None,
        &[],
        &prepared.file_extras,
        &DesignRow::Bound(source),
        &db,
    )
    .expect("encode recovery for the bound row");
    let recovered = design_from_str(&recovery_text).expect("decode recovery");
    assert_eq!(recovered.metadata.title, TITLE);
    assert_eq!(recovered.metadata.id, newborn_id);
    assert_eq!(recovered.metadata.created_at, saved.metadata.created_at);
}

/// Fails when a later autosave of the same open document, or one made from
/// the extras a finished Save hands back, solves the variant's compatibility color again.
#[test]
fn the_autosaves_of_one_document_solve_the_compatibility_color_once() {
    let db = Arc::new(Mutex::new(
        Database::new(Some(":memory:")).expect("in-memory database"),
    ));
    let mut design = round_brilliant();
    design.material.name = Some("Sapphire".to_owned());
    design.material = design.material.with_color_variant(Some(VariantChoice {
        key: "user.autosave".to_owned(),
        label: "Autosave Test".to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(580.0, 40.0, 0.4)],
            vec![AbsorptionBand::new(450.0, 30.0, 0.1)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 5.5,
    }));
    let extras = DesignFileExtras::default();
    let autosave = |design: &Design, extras: &DesignFileExtras| {
        encode_autosave_design(design.clone(), None, &[], extras, &DesignRow::None, &db).expect("encodes")
    };

    autosave(&design, &extras);
    // A save worker takes its own clone of the extras, which shares the solved color.
    let on_a_worker = |design: &Design, owned: DesignFileExtras| autosave(design, &owned);
    on_a_worker(&design, extras.clone());
    let saved = extras
        .clone()
        .with_prepared_data(extras.metadata.clone(), extras.attachments.clone());
    autosave(&design, &saved);
    assert_eq!(extras.compat_color.solves(), 1);

    // Control: another host is solved once more.
    design.material.name = Some("Ruby".to_owned());
    autosave(&design, &saved);
    assert_eq!(extras.compat_color.solves(), 2);
}

/// A save marks a design that did not solve as a draft, and nothing else.
#[test]
fn the_draft_flag_follows_the_save() {
    let design = round_brilliant();
    let draft = design_file_text(&design, None, &DesignExtras::default(), true).expect("text");
    assert!(design_from_str(&draft).expect("opens").draft);
    let ordinary = design_file_text(&design, None, &DesignExtras::default(), false).expect("text");
    assert!(!design_from_str(&ordinary).expect("opens").draft);
}

/// A file is routed by what it holds: a design file is a design file, and anything else
/// is not.
#[test]
fn a_file_is_routed_by_its_content_not_its_name() {
    let design = round_brilliant();
    let design_text =
        design_file_text(&design, None, &DesignExtras::default(), false).expect("text");
    assert_eq!(detect_kind(design_text.as_bytes()), FileKind::Design);
    assert_eq!(detect_kind(b"hello = 1\n"), FileKind::Unknown);
}

/// A design file from a newer version is refused with a message that says so and names
/// both versions.
#[test]
fn a_newer_version_is_refused_with_a_clear_message() {
    let text = design_file_text(&round_brilliant(), None, &DesignExtras::default(), false)
        .expect("text")
        .replacen("version = 1", "version = 99", 1);
    let error = design_from_str(&text).expect_err("a newer version must not open");
    let message = design_open_error_message(Path::new("future.psdd"), &error);
    assert!(message.contains("future.psdd"), "{message}");
    assert!(message.contains("newer version"), "{message}");
    assert!(message.contains("99"), "{message}");
}

fn save(path: &Path, text: &str) -> Result<(), String> {
    let stage = stage_bytes(path, text.as_bytes())?;
    FinalTarget::observe(path.to_path_buf(), true)
        .map_err(|error| error.to_string())?
        .publish(stage, true)
        .map(|_| ())
}

/// The write replaces the file, keeps the previous contents as `.bak`, and leaves no
/// staging file behind.
#[test]
fn the_design_file_write_replaces_atomically_and_keeps_one_backup() {
    let folder = tempfile::tempdir().expect("save directory");
    let dir = folder.path();
    let path = dir.join("round.psdd");

    save(&path, "first").expect("first write");
    assert!(
        !dir.join("round.psdd.bak").exists(),
        "a first save has nothing to back up"
    );
    save(&path, "second").expect("second write");

    assert_eq!(std::fs::read_to_string(&path).expect("read"), "second");
    assert_eq!(
        std::fs::read_to_string(dir.join("round.psdd.bak")).expect("read backup"),
        "first"
    );
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["round.psdd", "round.psdd.bak"]);
}

#[cfg(unix)]
#[test]
fn a_checked_save_takes_a_symbolic_link_at_the_backup_name_as_the_backup() {
    let dir = tempfile::tempdir().expect("save directory");
    let path = dir.path().join("round.psdd");
    let backup = dir.path().join("round.psdd.bak");
    let unrelated = dir.path().join("other");
    std::fs::write(&path, "original design").expect("write previous design");
    std::fs::write(&unrelated, "unrelated bytes").expect("write link target");
    std::os::unix::fs::symlink(&unrelated, &backup).expect("link the backup name");

    let target = FinalTarget::observe(path.clone(), true).expect("the link is replaced later");
    assert_eq!(target.confirmed_backup().as_ref(), Some(&backup));
    assert_eq!(std::fs::read_to_string(&path).expect("previous design"), "original design");
    assert_eq!(std::fs::read_link(&backup).expect("unchanged link"), unrelated);
    assert_eq!(std::fs::read_to_string(unrelated).expect("link target"), "unrelated bytes");
    assert_eq!(std::fs::read_dir(dir.path()).expect("list outputs").count(), 3);
}

#[cfg(unix)]
#[test]
fn replacing_a_backup_link_does_not_change_its_target() {
    let folder = tempfile::tempdir().expect("save directory");
    let dir = folder.path();
    let path = dir.join("round.psdd");
    let backup = dir.join("round.psdd.bak");
    let unrelated = dir.join("other");
    std::fs::write(&path, "original design").expect("write previous design");
    std::fs::write(&unrelated, "unrelated bytes").expect("write link target");
    std::os::unix::fs::symlink(&unrelated, &backup).expect("link the backup name");

    save(&path, "new design").expect("replace design");
    assert_eq!(
        std::fs::read_to_string(&unrelated).expect("read link target"),
        "unrelated bytes"
    );
    assert_eq!(
        std::fs::read_to_string(&backup).expect("read backup"),
        "original design"
    );
    assert!(
        !std::fs::symlink_metadata(backup)
            .expect("backup metadata")
            .is_symlink()
    );
}
