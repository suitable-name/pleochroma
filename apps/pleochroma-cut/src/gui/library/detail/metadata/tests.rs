use super::*;
use crate::{
    DiagramDetailData, MetadataDraft,
    gui::library::{detail::target::DetailRequest, row_write::stored_results},
    settings::WorkerSettings,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_rules::{SlintTree, SourceText};
use pleochroma_vault::model::{
    detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, field_set::FieldSet,
};
use std::path::Path;

mod open_draft;

fn open_library(path: &Path) -> Database {
    Database::new(Some(path.to_str().expect("a UTF-8 test path"))).unwrap()
}

/// A design of the local library, saved as `local://<title>.asc`.
fn design(db: &Database, title: &str, detail: &FacetingDiagramDetail) -> i64 {
    let entry = FacetingDiagramEntry {
        title: title.to_owned(),
        url: format!("local://{title}.asc"),
        design_id: String::new(),
    };
    db.save_design(&entry, detail, pleochroma_vault::local::LOCAL_SOURCE_ID)
        .unwrap()
}

/// The draft an editor that loaded row `id` now opens.
fn origin_of(db: &Database, id: i64) -> DraftOrigin {
    let row = own_writes::loaded(db, id);
    let target = CommittedDetail::for_test(id, &local_revision(row.updated_at), &row.url);
    DraftOrigin::capture(db, target).unwrap()
}

fn titled(title: &str) -> MetadataPatch {
    MetadataPatch {
        title: Some(title.to_owned()),
        ..MetadataPatch::default()
    }
}

/// The draft of the title `title` and the eight texts in the order of [`FIELDS`].
fn draft_of(title: &str, texts: [&str; FIELDS.len()]) -> MetadataDraft {
    let [designer, shape, facets, lw_ratio, hw_ratio, cw_ratio, pw_ratio, volume] =
        texts.map(Into::into);
    MetadataDraft {
        title: title.into(),
        designer,
        shape,
        facets,
        lw_ratio,
        hw_ratio,
        cw_ratio,
        pw_ratio,
        volume,
    }
}

/// A draft of another library file is refused, and the refusal is not one of a stale card.
#[test]
fn a_patch_for_another_library_file_asks_for_a_restart() {
    let directory = tempfile::tempdir().unwrap();
    let db = open_library(&directory.path().join("metadata_here.db"));
    design(&db, "Here", &FacetingDiagramDetail::default());
    let other = open_library(&directory.path().join("metadata_other.db"));
    let other_id = design(&other, "Here", &FacetingDiagramDetail::default());
    let origin = origin_of(&other, other_id);

    let error = write_patch(&db, &origin, titled("New")).expect_err("another library");

    assert_eq!(error.to_string(), row_write::LIBRARY_REPLACED);
    assert!(error.downcast_ref::<row_write::OutOfDate>().is_none());
}

/// A refused number names the field by the label the dialog shows, never by its column.
#[test]
fn a_refused_number_names_the_dialogs_field() {
    let directory = tempfile::tempdir().unwrap();
    let db = open_library(&directory.path().join("labels.db"));
    let id = design(&db, "labels", &FacetingDiagramDetail::default());
    let origin = origin_of(&db, id);
    for (at, label) in [
        (3, "L/W Ratio"),
        (4, "H/W Ratio"),
        (5, "C/W Ratio"),
        (6, "P/W Ratio"),
        (7, "Volume"),
    ] {
        for bad in ["abc", "0", "inf", "-1", "NaN"] {
            let mut texts = [""; FIELDS.len()];
            texts[at] = bad;
            let error = build_patch(&origin, &draft_of("labels", texts))
                .err()
                .map(|error| error.to_string());
            assert_eq!(
                error,
                Some(format!("{label}: enter a positive number.")),
                "{label} {bad}"
            );
        }
    }

    let dialog = pleochroma_cut_test_support::app_source::source(
        "ui/components/metadata_editor_dialog.slint",
    )
    .code_and_strings();
    for (_, _, label) in FIELDS {
        let shown = match label {
            "Shape" => format!("accessible-label: \"{label}\""),
            "Volume" => format!("label: \"{label} ("),
            _ => format!("label: \"{label}:\""),
        };
        assert!(dialog.contains(&shown), "{shown}");
    }
}

/// Puts row `id` on screen as the committed detail of `ui`.
fn committed(ui: &MainWindow, db: &Database, id: i64) -> CommittedDetail {
    let row = own_writes::loaded(db, id);
    let request = DetailRequest::begin(ui, id);
    ui.global::<LibraryModel>()
        .set_current_detail(DiagramDetailData {
            id: i32::try_from(id).unwrap(),
            url: row.url.as_str().into(),
            title: row.title.as_str().into(),
            ..DiagramDetailData::default()
        });
    request.install(ui, &local_revision(row.updated_at));
    CommittedDetail::capture(ui).unwrap()
}

#[test]
fn title_only_checked_patch_keeps_precision_null_and_uneditable_fields() {
    let directory = tempfile::tempdir().unwrap();
    let db = open_library(&directory.path().join("metadata.db"));
    let detail = FacetingDiagramDetail {
        lw_ratio: Some("1.23456".to_owned()),
        tw_ratio: Some("0.34567".to_owned()),
        mirror_symmetry: None,
        ..Default::default()
    };
    let id = design(&db, "Original", &detail);
    let mut writer = row_write::bind(&db).unwrap();
    let before = own_writes::loaded(&db, id);
    writer
        .write(&db, |conn| apply_patch(conn, &before, &titled("After")))
        .unwrap();
    assert!(
        writer
            .write(&db, |conn| apply_patch(conn, &before, &titled("Stale")))
            .is_err()
    );
    let record = db.get_diagram_full(id).unwrap().unwrap();
    assert_eq!(record.title, "After");
    assert_eq!(record.lw_ratio.as_deref(), Some("1.23456"));
    assert_eq!(record.tw_ratio.as_deref(), Some("0.34567"));
    assert_eq!(record.mirror_symmetry, None);
}

/// The dialog seeds itself from the stored values (`exact_text`) and hands them back unchanged
/// on a title-only save. Every untouched field, whether set, unknown (NULL) or beyond three
/// decimals, stays `Keep`; a rejected value builds no patch and a second save from the same
/// stale origin is refused after a first one landed, so the draft (which the dialog keeps on an
/// `Err`) is never written over newer data.
#[test]
fn a_title_only_save_from_the_seeded_dialog_touches_no_other_field() {
    let directory = tempfile::tempdir().unwrap();
    let db = open_library(&directory.path().join("metadata_draft.db"));
    let detail = FacetingDiagramDetail {
        lw_ratio: Some("1.23456".to_owned()),
        facets_count: Some("57".to_owned()),
        shape: None,
        ..Default::default()
    };
    let id = design(&db, "Draft", &detail);
    let origin = origin_of(&db, id);
    let seeded: Vec<String> = origin.fields.iter().map(exact_text).collect();
    let draft = |overrides: &[(usize, &str)]| {
        let mut texts = seeded.clone();
        for (index, text) in overrides {
            texts[*index] = (*text).to_owned();
        }
        texts
    };
    let build = |title: &str, texts: &[String]| {
        build_patch(
            &origin,
            &draft_of(title, std::array::from_fn(|index| texts[index].as_str())),
        )
    };

    let renamed = build("Draft renamed", &seeded).unwrap();
    assert_eq!(renamed, titled("Draft renamed"));
    // 3 is lw_ratio: an invalid number is rejected without a patch (the dialog stays open).
    assert!(build("Draft", &draft(&[(3, "not a number")])).is_err());
    assert!(build("   ", &seeded).is_err(), "a blank title is rejected");

    let mut writer = row_write::bind(&db).unwrap();
    writer
        .write(&db, |conn| apply_patch(conn, &origin.row, &renamed))
        .unwrap();
    let again = build("Another title", &seeded).unwrap();
    assert!(
        writer
            .write(&db, |conn| apply_patch(conn, &origin.row, &again))
            .is_err(),
        "conflicting revision"
    );
    let record = db.get_diagram_full(id).unwrap().unwrap();
    assert_eq!(record.title, "Draft renamed");
    assert_eq!(record.lw_ratio.as_deref(), Some("1.23456"));
    assert_eq!(record.facets_count.as_deref(), Some("57"));
    assert_eq!(record.shape, None);
}

/// The dialog closes only on an acknowledged write. A write refused for a conflicting revision
/// (driven through the production patch and guarded transaction) keeps the dialog open with its
/// text; a successful write closes it.
#[test]
fn a_conflicting_revision_write_keeps_the_dialog_open_and_a_success_closes_it() {
    let directory = tempfile::tempdir().unwrap();
    let db = open_library(&directory.path().join("metadata_outcome.db"));
    let id = design(&db, "Outcome", &FacetingDiagramDetail::default());
    let mut writer = row_write::bind(&db).unwrap();
    let row = own_writes::loaded(&db, id);
    let first = writer
        .write(&db, |conn| apply_patch(conn, &row, &titled("First")))
        .map_err(|error| error.to_string());
    assert_eq!(draft_outcome(&first), DraftOutcome::Close);
    let conflict = writer
        .write(&db, |conn| apply_patch(conn, &row, &titled("Second")))
        .map_err(|error| error.to_string());
    assert!(conflict.is_err());
    assert_eq!(draft_outcome(&conflict), DraftOutcome::KeepOpen);
    assert_eq!(db.get_diagram_full(id).unwrap().unwrap().title, "First");
}

/// After the metadata editor's write a result for the revision loaded before it is still
/// stored; after another window's write it is not.
#[test]
fn a_metadata_save_of_this_window_keeps_the_loaded_revision_storable() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata_own.db");
    let db = open_library(&path);
    let id = design(&db, "Own", &FacetingDiagramDetail::default());
    let from = own_writes::loaded(&db, id);
    let origin = origin_of(&db, id);
    assert!(
        write_patch(&db, &origin, titled("Own, edited"))
            .unwrap()
            .is_some()
    );
    assert!(own_writes::takes_a_result(&db, &from));
    open_library(&path)
        .rename_diagram_entry(id, "Another window")
        .unwrap();
    assert!(!own_writes::takes_a_result(&db, &from), "a foreign write");
}

#[test]
fn a_designer_edited_in_the_dialog_survives_a_re_import() {
    let directory = tempfile::tempdir().unwrap();
    let db = open_library(&directory.path().join("metadata_designer.db"));
    let detail = FacetingDiagramDetail {
        designer_info: Some("Ada; Journal".to_owned()),
        designer: Some("Ada".to_owned()),
        source_citation: Some("Journal".to_owned()),
        ..Default::default()
    };
    let id = design(&db, "Own", &detail);
    let origin = origin_of(&db, id);
    let patch = build_patch(
        &origin,
        &draft_of("Own", ["Grace", "", "", "", "", "", "", ""]),
    )
    .unwrap();

    assert!(write_patch(&db, &origin, patch).unwrap().is_some());

    let record = db.get_diagram_full(id).unwrap().unwrap();
    assert_eq!(record.designer, None);
    assert!(
        record.hand_edits.contains(
            FieldSet::DESIGNER_INFO
                .with(FieldSet::DESIGNER)
                .with(FieldSet::SOURCE_CITATION)
        )
    );
    assert!(!record.hand_edits.contains(FieldSet::SHAPE));
}

#[test]
fn a_draft_becomes_keep_clear_set_or_an_error() {
    let ratio = |original: &Value, raw: &str| number_edit(original, raw, "L/W Ratio");
    let real = Value::Real(1.23456);
    assert_eq!(ratio(&real, "1.23456").unwrap(), FieldEdit::Keep);
    assert_eq!(ratio(&real, "").unwrap(), FieldEdit::Clear);
    assert_eq!(ratio(&real, " 1.23457 ").unwrap(), FieldEdit::Set(1.23457));
    assert_eq!(ratio(&Value::Null, "").unwrap(), FieldEdit::Keep);
    assert_eq!(ratio(&Value::Null, "1.5").unwrap(), FieldEdit::Set(1.5));
    let comma = Value::Text("1,76".to_owned());
    assert_eq!(ratio(&comma, "1,76").unwrap(), FieldEdit::Keep);
    for bad in ["NaN", "inf", "-inf", "1e999", "0", "-0.5", "abc"] {
        assert!(ratio(&Value::Null, bad).is_err(), "{bad}");
    }

    let round = Value::Text("Round".to_owned());
    assert_eq!(text_edit(&round, "Round"), FieldEdit::Keep);
    assert_eq!(text_edit(&round, "  "), FieldEdit::Clear);
    assert_eq!(text_edit(&round, " Oval "), FieldEdit::Set("Oval".to_owned()));

    let directory = tempfile::tempdir().unwrap();
    let db = open_library(&directory.path().join("metadata_rows.db"));
    let detail = FacetingDiagramDetail {
        facets_count: Some("57".to_owned()),
        ..Default::default()
    };
    let origin = origin_of(&db, design(&db, "Draft", &detail));
    let facets = |raw: &str| {
        build_patch(
            &origin,
            &draft_of("Draft", ["", "", raw, "", "", "", "", ""]),
        )
    };
    assert_eq!(
        facets("57+8").unwrap().facets_count,
        FieldEdit::Set("57+8".to_owned())
    );
    assert!(facets("x").is_err());
    let title = |title: &str| {
        build_patch(
            &origin,
            &draft_of(title, ["", "", "57", "", "", "", "", ""]),
        )
    };
    assert_eq!(title("Draft").unwrap().title, None);
    assert_eq!(title("Draft ").unwrap().title, None);
    assert_eq!(title("New").unwrap().title.as_deref(), Some("New"));
    assert!(title("  ").is_err());
}

#[test]
fn a_draft_fills_each_column_from_its_own_field() {
    let directory = tempfile::tempdir().unwrap();
    let db = open_library(&directory.path().join("metadata_columns.db"));
    let id = design(&db, "Draft", &FacetingDiagramDetail::default());
    let origin = origin_of(&db, id);
    let typed = MetadataDraft {
        title: "T".into(),
        designer: "D".into(),
        shape: "Oval".into(),
        facets: "57+8".into(),
        lw_ratio: "1.1".into(),
        hw_ratio: "0.6".into(),
        cw_ratio: "0.17".into(),
        pw_ratio: "0.44".into(),
        volume: "0.42".into(),
    };

    let patch = build_patch(&origin, &typed).unwrap();

    assert_eq!(
        patch,
        MetadataPatch {
            title: Some("T".to_owned()),
            designer_info: FieldEdit::Set("D".to_owned()),
            shape: FieldEdit::Set("Oval".to_owned()),
            facets_count: FieldEdit::Set("57+8".to_owned()),
            lw_ratio: FieldEdit::Set(1.1),
            hw_ratio: FieldEdit::Set(0.6),
            cw_ratio: FieldEdit::Set(0.17),
            pw_ratio: FieldEdit::Set(0.44),
            volume: FieldEdit::Set(0.42),
            ..MetadataPatch::default()
        }
    );
}

#[test]
fn a_shape_from_the_metadata_editor_keeps_them_too() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata_pictures.db");
    let db = open_library(&path);
    let id = design(&db, "Pictures", &FacetingDiagramDetail::default());
    stored_results::store(&db, id);
    assert_eq!(stored_results::rows(&path, id), [1; 5]);

    let alone = MetadataPatch {
        shape: FieldEdit::Set("Pear".to_owned()),
        ..MetadataPatch::default()
    };
    let with_ratio = MetadataPatch {
        shape: FieldEdit::Set("Oval".to_owned()),
        lw_ratio: FieldEdit::Set(1.5),
        ..MetadataPatch::default()
    };
    for (patch, shape, lw_ratio) in [(alone, "Pear", None), (with_ratio, "Oval", Some("1.5"))] {
        let origin = origin_of(&db, id);
        assert!(write_patch(&db, &origin, patch).unwrap().is_some(), "{shape}");
        let record = db.get_diagram_full(id).unwrap().unwrap();
        assert_eq!(record.shape.as_deref(), Some(shape));
        assert_eq!(record.lw_ratio.as_deref(), lw_ratio, "{shape}");
        assert_eq!(stored_results::rows(&path, id), [1; 5], "{shape}");
    }

    let origin = origin_of(&db, id);
    let before = db.entry_updated_at(id).unwrap();
    assert!(
        write_patch(&db, &origin, MetadataPatch::default())
            .unwrap()
            .is_none()
    );
    assert_eq!(db.entry_updated_at(id).unwrap(), before);
}

const FIELD_ORDER: [MetadataField; 9] = [
    MetadataField::Title,
    MetadataField::Designer,
    MetadataField::Shape,
    MetadataField::Facets,
    MetadataField::LwRatio,
    MetadataField::HwRatio,
    MetadataField::CwRatio,
    MetadataField::PwRatio,
    MetadataField::Volume,
];

/// Puts `text` into the draft's `field`.
fn put(draft: &mut MetadataDraft, field: MetadataField, text: &str) {
    let slot = match field {
        MetadataField::Title => &mut draft.title,
        MetadataField::Designer => &mut draft.designer,
        MetadataField::Shape => &mut draft.shape,
        MetadataField::Facets => &mut draft.facets,
        MetadataField::LwRatio => &mut draft.lw_ratio,
        MetadataField::HwRatio => &mut draft.hw_ratio,
        MetadataField::CwRatio => &mut draft.cw_ratio,
        MetadataField::PwRatio => &mut draft.pw_ratio,
        MetadataField::Volume => &mut draft.volume,
    };
    *slot = text.into();
}

/// The line at a field and the refusal of the save are one rule.
#[test]
fn every_field_is_judged_by_the_rule_of_the_save() {
    let directory = tempfile::tempdir().unwrap();
    let db = open_library(&directory.path().join("metadata_fields.db"));
    let id = design(&db, "Stone", &FacetingDiagramDetail::default());
    let origin = origin_of(&db, id);
    let seeded = draft_of("Stone", [""; FIELDS.len()]);
    let texts = [
        "", "abc", "0", "-1", "inf", "1e999", "1.5", "1,5", "57", "57+8", "45+R",
    ];
    for field in FIELD_ORDER {
        let stored = if field == MetadataField::Title {
            "Stone"
        } else {
            ""
        };
        for text in texts {
            let accepted = match field {
                MetadataField::Title => !text.is_empty(),
                MetadataField::Designer | MetadataField::Shape => true,
                MetadataField::Facets => ["", "0", "57", "57+8", "45+R"].contains(&text),
                _ => ["", "1.5", "1,5", "57", "57+8"].contains(&text),
            };
            let mut draft = seeded.clone();
            put(&mut draft, field, text);
            assert_eq!(
                field_problem(field, text, stored).is_none(),
                accepted,
                "{field:?} {text:?}"
            );
            assert_eq!(
                build_patch(&origin, &draft).is_ok(),
                accepted,
                "{field:?} {text:?}"
            );
        }
    }

    let patch = |field, text| {
        let mut draft = seeded.clone();
        put(&mut draft, field, text);
        build_patch(&origin, &draft).unwrap()
    };
    assert_eq!(
        patch(MetadataField::LwRatio, "1,5").lw_ratio,
        FieldEdit::Set(1.5)
    );
    assert_eq!(
        patch(MetadataField::Facets, "57+8").facets_count,
        FieldEdit::Set("57+8".to_owned())
    );
}

/// The exact sentences, and an untouched text is never judged.
#[test]
fn a_field_says_what_to_type_and_leaves_old_values_alone() {
    use MetadataField::{Designer, Facets, LwRatio, Shape, Title, Volume};
    const FACETS: &str = "Facet Count: enter a number, for example 57 or 57+8.";
    const RATIO: &str = "L/W Ratio: enter a positive number.";
    for (field, typed, stored, answer) in [
        (Title, "  ", "Stone", Some("Enter a title.")),
        (Title, "", "", None),
        (Facets, "abc", "57", Some(FACETS)),
        (Facets, "", "57", None),
        (LwRatio, "0", "1.1", Some(RATIO)),
        (Volume, "-1", "", Some("Volume: enter a positive number.")),
        (LwRatio, "1,76", "1,76", None),
        (LwRatio, "1,76", "1.1", None),
        (LwRatio, "1,76 + 0.5", "1.1", Some(RATIO)),
        (Designer, "", "Ada", None),
        (Shape, "anything", "", None),
    ] {
        assert_eq!(
            field_problem(field, typed, stored).as_deref(),
            answer,
            "{field:?} {typed:?} {stored:?}"
        );
    }

    let directory = tempfile::tempdir().unwrap();
    let db = open_library(&directory.path().join("metadata_sentences.db"));
    let origin = origin_of(&db, design(&db, "Stone", &FacetingDiagramDetail::default()));
    for facets in ["", "abc"] {
        let error = build_patch(&origin, &draft_of("", ["", "", facets, "", "", "", "", ""]))
            .err()
            .map(|error| error.to_string());
        assert_eq!(error.as_deref(), Some("Enter a title."), "{facets:?}");
    }
}

/// The callback takes the typed text first and the stored one second.
#[test]
fn the_metadata_handler_answers_for_a_field() {
    on_ui_thread(|| {
        let directory = tempfile::tempdir().unwrap();
        let db = Arc::new(Mutex::new(open_library(
            &directory.path().join("metadata_handler.db"),
        )));
        let ui = MainWindow::new().expect("the window is built");
        setup_save_metadata_callback(&ui, &db, &Arc::new(Mutex::new(LibrarySource::Local)));
        let model = ui.global::<LibraryModel>();
        let answer = |typed: &str, stored: &str| {
            model.invoke_metadata_problem(MetadataField::Title, typed.into(), stored.into())
        };
        assert_eq!(answer("", "Stone").as_str(), "Enter a title.");
        assert_eq!(answer("Stone", "").as_str(), "");
    });
}

/// The hint of Facet Count and the reader agree about the number after the plus.
#[test]
fn the_facet_count_hint_says_what_the_second_number_is() {
    let source = SourceText::new(
        "metadata_editor_dialog.slint",
        include_str!("../../../../../ui/components/metadata_editor_dialog.slint"),
    )
    .expect("a Slint source");
    let tree = SlintTree::new(&source);
    let hint = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "MetaField")
        .map(|id| tree.bindings(id))
        .find(|bindings| {
            bindings
                .iter()
                .any(|binding| binding.name == "label" && binding.value == "\"Facet Count:\"")
        })
        .and_then(|bindings| bindings.into_iter().find(|binding| binding.name == "hint"))
        .map(|binding| binding.value);
    assert_eq!(
        hint.as_deref(),
        Some(
            "\"How many facets the finished stone has. A second number after a plus is the \
             girdle: 57+8 means 57 facets and 8 girdle facets.\""
        )
    );
    assert_eq!(parse_facets_count(Some("57+8")), (Some(57), Some(8)));
    assert_eq!(parse_facets_count(Some("57")), (Some(57), Some(0)));
    assert!(!source.code_and_strings().contains("culet"));
}

/// The second number of a typed facet count is stored as girdle facets.
#[test]
fn a_typed_facet_count_fills_the_girdle_column() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata_girdle.db");
    let db = open_library(&path);
    let id = design(&db, "Girdle", &FacetingDiagramDetail::default());
    let origin = origin_of(&db, id);
    let edit = build_patch(
        &origin,
        &draft_of("Girdle", ["", "", "57+8", "", "", "", "", ""]),
    )
    .unwrap();
    assert!(write_patch(&db, &origin, edit).unwrap().is_some());

    let stored: (i64, i64, String) = Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT facets, girdle_facets, facets_count FROM diagram_details WHERE entry_id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(stored, (57, 8, "57+8".to_owned()));
}

/// Puts the dialog in the opening state and lands `answer`.
fn land(
    ui: &MainWindow,
    context: &MetadataContext,
    origin: &RefCell<Option<Arc<DraftOrigin>>>,
    asked: &CommittedDetail,
    answer: Result<Result<DraftOrigin>, Lost>,
) {
    let model = ui.global::<LibraryModel>();
    model.set_metadata_editor_open(false);
    model.set_metadata_editor_opening(true);
    origin.replace(None);
    land_draft(ui, context, origin, asked, answer);
    assert!(!model.get_metadata_editor_opening());
}

#[test]
fn a_draft_opens_the_dialog_or_says_why_not() {
    on_ui_thread(|| {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("metadata_landing.db");
        let copy = directory.path().join("metadata_landing_copy.db");
        let first = {
            let db = open_library(&path);
            let first = design(&db, "First", &FacetingDiagramDetail::default());
            design(&db, "Second", &FacetingDiagramDetail::default());
            first
        };
        std::fs::copy(&path, &copy).unwrap();
        let db = Arc::new(Mutex::new(open_library(&path)));
        let other = open_library(&copy);
        let source = Arc::new(Mutex::new(LibrarySource::Local));
        let ui = MainWindow::new().expect("the window is built");
        setup_save_metadata_callback(&ui, &db, &source);
        let model = ui.global::<LibraryModel>();

        // Before the library is open there is no identity to compare with.
        let second_window = MainWindow::new().expect("the window is built");
        setup_save_metadata_callback(&second_window, &db, &source);
        committed(&second_window, &db.lock().unwrap(), first);
        second_window
            .global::<LibraryModel>()
            .invoke_open_metadata_editor();
        assert!(
            !second_window
                .global::<LibraryModel>()
                .get_metadata_editor_opening()
        );
        assert_eq!(
            second_window.get_toast_message().as_str(),
            "Could not open metadata: No library is open"
        );
        assert_eq!(second_window.get_toast_type().as_str(), "error");

        vault_desk::install(&db);
        let library = db.lock().unwrap();

        // The callback asks nothing in these cases, and says nothing.
        committed(&ui, &library, first);
        model.set_metadata_editor_open(true);
        model.invoke_open_metadata_editor();
        assert!(!model.get_metadata_editor_opening(), "the dialog is open");
        model.set_metadata_editor_open(false);
        *source.lock().unwrap() = LibrarySource::Remote(WorkerSettings::default());
        model.invoke_open_metadata_editor();
        assert!(!model.get_metadata_editor_opening(), "a remote library");
        *source.lock().unwrap() = LibrarySource::Local;
        model.set_selected_entry_id(-1);
        model.invoke_open_metadata_editor();
        assert!(!model.get_metadata_editor_opening(), "nothing committed");
        committed(&ui, &library, first);
        model.set_metadata_editor_opening(true);
        model.invoke_open_metadata_editor();
        assert!(model.get_metadata_editor_opening(), "already on its way");
        assert_eq!(ui.get_toast_message().as_str(), "");

        let origin = RefCell::new(None);
        let context = MetadataContext {
            db: Arc::clone(&db),
            source: Arc::clone(&source),
        };
        let draft = |db: &Database, target: &CommittedDetail| {
            DraftOrigin::capture(db, target.clone()).unwrap()
        };
        let target = committed(&ui, &library, first);
        land(&ui, &context, &origin, &target, Ok(Ok(draft(&library, &target))));
        assert!(model.get_metadata_editor_open());
        assert_eq!(model.get_metadata_editor_seed().title.as_str(), "First");
        assert!(origin.borrow().is_some());

        let late = draft(&library, &target);
        committed(&ui, &library, first + 1);
        land(&ui, &context, &origin, &target, Ok(Ok(late)));
        assert!(!model.get_metadata_editor_open());
        assert_eq!(ui.get_toast_message().as_str(), "");

        let target = committed(&ui, &library, first);
        drop(library);
        for (answer, said) in [
            (
                Ok(Ok(draft(&other, &target))),
                crate::gui::library::row_write::LIBRARY_REPLACED,
            ),
            (
                Ok(Err(anyhow::anyhow!("The metadata row cannot be read"))),
                "The metadata row cannot be read",
            ),
            (
                Err(Lost::Panicked),
                "The metadata could not be read: the work stopped because of an internal error.",
            ),
        ] {
            land(&ui, &context, &origin, &target, answer);
            assert!(!model.get_metadata_editor_open(), "{said}");
            assert_eq!(ui.get_toast_message().as_str(), said);
            assert_eq!(ui.get_toast_type().as_str(), "error", "{said}");
        }
    });
}

#[test]
fn the_dialog_closes_only_after_an_acknowledged_save() {
    on_ui_thread(|| {
        let directory = tempfile::tempdir().unwrap();
        let db = open_library(&directory.path().join("metadata_saved.db"));
        let id = design(&db, "Saved", &FacetingDiagramDetail::default());
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<LibraryModel>();
        let save = |answer| {
            model.set_metadata_editor_open(true);
            model.set_metadata_editor_busy(true);
            let written = show_save(&ui, answer);
            assert!(!model.get_metadata_editor_busy());
            written
        };

        // The silent case first: a message stays on screen until the next one.
        assert!(save(Ok(Ok((None, db.own_writes())))).is_none());
        assert!(!model.get_metadata_editor_open());
        assert_eq!(ui.get_toast_message().as_str(), "");

        let row = own_writes::loaded(&db, id);
        assert!(save(Ok(Ok((Some(row), db.own_writes())))).is_some());
        assert!(!model.get_metadata_editor_open());
        assert_eq!(ui.get_toast_message().as_str(), "Metadata updated.");
        assert_eq!(ui.get_toast_type().as_str(), "success");

        let refused = crate::gui::library::row_write::LIBRARY_REPLACED;
        assert!(save(Ok(Err(refused.to_owned()))).is_none());
        assert!(model.get_metadata_editor_open());
        assert_eq!(
            ui.get_toast_message().as_str(),
            format!("Metadata update failed: {refused}")
        );
        assert_eq!(ui.get_toast_type().as_str(), "error");

        assert!(save(Err(Lost::NotStarted("no thread".into()))).is_none());
        assert!(model.get_metadata_editor_open());
        assert!(
            ui.get_toast_message()
                .starts_with("The metadata could not be saved")
        );
        assert_eq!(ui.get_toast_type().as_str(), "error");
    });
}
