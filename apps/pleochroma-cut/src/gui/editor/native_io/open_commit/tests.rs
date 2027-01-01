use super::*;
use crate::gui::{
    editor::native_io::{autosave::encode_autosave_design, catalogue::DesignRow},
    library::row_write,
};
use pleochroma_cut_core::native::design_from_str;
use pleochroma_formats::native::design::AttachmentRole;
use pleochroma_formats::native::design::is_uuid;
use pleochroma_vault::{
    db::sqlite::Database,
    local::{LOCAL_SOURCE_ID, import_asc, supplied_fields},
};

const SCHEDULE: &str = "GemCad 5.0\ng 96 0.0\ny 6 y\nI 1.72\nH Ring\n\
    a -41.000000 0.64991234 92 n 1 84 76 68 60\na 41.000000 0.5 92 n T\n";

/// A library file in a folder of its own with one entry, and that entry's binding.
fn library() -> (tempfile::TempDir, Database, CatalogueSource) {
    let dir = tempfile::tempdir().expect("folder");
    let db = Database::new(dir.path().join("vault.sqlite").to_str()).expect("library");
    let parsed = import_asc("ring.asc", SCHEDULE, None).expect("a valid schedule");
    let id = db
        .save_design_with_extras(
            &parsed.entry,
            &parsed.detail,
            &parsed.extras,
            supplied_fields(&parsed.entry, &parsed.detail),
            LOCAL_SOURCE_ID,
        )
        .expect("stored");
    let source = CatalogueSource::capture(&db, id)
        .expect("looked")
        .expect("row");
    (dir, db, source)
}

#[test]
fn a_late_binding_lands_only_on_the_document_that_asked() {
    let (_dir, db, source) = library();
    let (_other_dir, other_db, _) = library();
    let id = source.row.id;
    let vault = row_write::bind(&db).expect("writer").identity();
    let other_vault = row_write::bind(&other_db).expect("writer").identity();
    let land = |vault: &VaultIdentity,
                replaced: bool,
                answer: Result<anyhow::Result<Option<CatalogueSource>>, Lost>| {
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        let asked = {
            let st = state.borrow();
            (Arc::clone(st.document_epoch()), st.content_revision())
        };
        if replaced {
            state.borrow_mut().replace_wholesale(EditorState::fresh());
        }
        let bound = land_binding(&state, &asked, vault, answer);
        let entry = state.borrow().source_entry_id;
        (bound, entry)
    };
    let found = || Ok(Ok(Some(source.clone())));
    assert_eq!(land(&vault, false, found()), (true, Some(id)));
    assert_eq!(land(&vault, true, found()), (false, None));
    assert_eq!(land(&other_vault, false, found()), (false, None));
    assert_eq!(land(&vault, false, Ok(Ok(None))), (false, None));
    let failed = Ok(Err(anyhow::anyhow!("x")));
    assert_eq!(land(&vault, false, failed), (false, None));
    assert_eq!(land(&vault, false, Err(Lost::Closed)), (false, None));
}

#[test]
fn an_opened_file_says_the_recovery_once() {
    let lead = "Loaded 'a.psdd'.";
    let said = |notes, recovery, problem| opened_message(lead, notes, recovery, problem);
    assert_eq!(
        said(["", "", "", ""], None, false),
        (lead.to_owned(), MessageKind::Success)
    );
    assert_eq!(
        said(["", "", "", ""], Some("R."), false),
        ("Loaded 'a.psdd'. R.".to_owned(), MessageKind::Warning)
    );
    assert_eq!(
        said([" M.", " D.", " L.", " P."], None, true),
        (
            "Loaded 'a.psdd'. M. D. L. P.".to_owned(),
            MessageKind::Warning
        )
    );
}

#[test]
fn a_design_files_printed_figures_arrive_in_the_session() {
    let design = EditorState::fresh().design.clone();
    let printed = pleochroma::geometry::stone_metrics::ExternalProportions {
        lw: Some(1.05),
        ..pleochroma::geometry::stone_metrics::ExternalProportions::default()
    };
    let state = design_file_state(
        design.clone(),
        Some(printed),
        DesignFileExtras::default(),
        Path::new("d/round.psdd"),
        false,
    );
    let held = state.session.printed_proportions().and_then(|p| p.lw);
    assert_eq!(held.map(f64::to_bits), Some(1.05_f64.to_bits()));
    assert!(!state.is_dirty());
    assert_eq!(state.history_position(), 0);

    // A bare `.asc` states no figures: its state is built without a seed.
    let plain = EditorState::opened(design);
    assert!(plain.printed_proportions().is_none());
}

/// The round brilliant as a bare `.asc` loads it.
fn loaded_round() -> LoadedDesign {
    LoadedDesign {
        design: crate::gui::editor::callbacks::test_window::round_brilliant(),
        warnings: Vec::new(),
        used_placeholder: false,
        asc_filename: Some("round.asc".to_owned()),
        original_asc_text: Some(SCHEDULE.to_owned()),
        metadata: DesignMetadata::default(),
        attachments: Vec::new(),
    }
}

#[test]
fn slow_nudges_of_an_opened_file_are_one_undo_step() {
    let design = crate::gui::editor::callbacks::test_window::round_brilliant();
    let native = design_file_state(
        design,
        None,
        DesignFileExtras::default(),
        Path::new("round.psdd"),
        false,
    );
    let plain = plain_design_state(loaded_round(), Path::new("round.asc"));
    for mut state in [native, plain] {
        let positions: Vec<usize> = [0, 1_400, 3_000]
            .into_iter()
            .map(|at| {
                state
                    .session
                    .nudge_displayed_angles(&[2], 0.5, std::time::Duration::from_millis(at))
                    .expect("the nudge applies")
                    .expect("the angle moves");
                state.history_position()
            })
            .collect();
        assert_eq!(positions, [1, 1, 2]);
    }
}

#[test]
fn an_opened_state_carries_what_its_file_says() {
    let design = crate::gui::editor::callbacks::test_window::round_brilliant();
    let lw = pleochroma::geometry::stone_metrics::ExternalProportions {
        lw: Some(1.05),
        ..pleochroma::geometry::stone_metrics::ExternalProportions::default()
    };
    let attachment = AttachmentBlob::new("notes.txt", AttachmentRole::Other, b"n".to_vec());
    let extras = DesignFileExtras::new(DesignMetadata::default(), vec![attachment.clone()]);
    let native = design_file_state(
        design,
        Some(lw),
        extras,
        Path::new("d/round.psdd"),
        true,
    );
    assert_eq!(native.asc_filename.as_deref(), Some("round.asc"));
    let held = native.session.printed_proportions().and_then(|p| p.lw);
    assert_eq!(held.map(f64::to_bits), Some(1.05_f64.to_bits()));
    assert!(native.used_placeholder);
    assert_eq!(*native.file_extras.attachments, vec![attachment]);
    assert!(native.has_design);
    assert_eq!(native.source_entry_id, None);
    assert!(!native.is_dirty());

    let path = Path::new("d/round.asc");
    let plain = plain_design_state(loaded_round(), path);
    assert_eq!(plain.asc_filename.as_deref(), Some("round.asc"));
    assert_eq!(plain.original_asc_text.as_deref(), Some(SCHEDULE));
    let again = plain_design_state(loaded_round(), path);
    assert_eq!(plain.design_uuid(), again.design_uuid());
    assert!(plain.has_design);
    assert_eq!(plain.source_entry_id, None);
    assert!(plain.session.printed_proportions().is_none());
}

#[test]
fn a_recovered_snapshot_keeps_the_id_of_its_design() {
    let db = Arc::new(Mutex::new(
        Database::new(Some(":memory:")).expect("in-memory library"),
    ));
    let editor = EditorState::fresh();
    let text = encode_autosave_design(
        editor.design.clone(),
        None,
        &[],
        &editor.file_extras,
        &DesignRow::None,
        &db,
    )
    .expect("encodes");
    let snapshot = Path::new("s/round.autosave.psdd");
    let file = Path::new("d/round.psdd");
    let id_of = |stored: Option<&str>, path: &Path| {
        let loaded = design_from_str(&text).expect("opens");
        let mut metadata = loaded.metadata;
        if let Some(stored) = stored {
            stored.clone_into(&mut metadata.id);
        }
        opened_file_extras(metadata, loaded.attachments, None, path)
            .metadata
            .id
    };

    assert_eq!(id_of(None, snapshot), editor.design_uuid());
    let (first, second) = (id_of(Some(""), snapshot), id_of(Some(""), snapshot));
    assert!(is_uuid(&first) && is_uuid(&second), "{first} {second}");
    assert_ne!(first, second);
    assert_eq!(id_of(None, file), editor.design_uuid());
    let (first, second) = (id_of(Some(""), file), id_of(Some(""), file));
    assert!(is_uuid(&first), "{first}");
    assert_eq!(first, second);
    let repaired = id_of(Some("no uuid"), file);
    assert!(is_uuid(&repaired) && repaired != "no uuid", "{repaired}");
}
