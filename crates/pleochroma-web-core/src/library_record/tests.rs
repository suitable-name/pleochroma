use super::*;
use pleochroma_vault::local::{ImportKind, ImportedAsc, ImportedExtras, import_bytes};

mod import_runs;

const ID_A: &str = "886313e1-3b8a-5372-9b90-0c9aee199e5d";

fn file(name: &str, bytes: &[u8]) -> AttachedFile {
    AttachedFile {
        name: name.to_owned(),
        url: String::new(),
        content: bytes.to_vec(),
    }
}

fn parsed(file_name: &str, bytes: &[u8]) -> ImportedAsc {
    ImportedAsc {
        entry: FacetingDiagramEntry {
            title: "Round".to_owned(),
            url: local_url(file_name),
            design_id: String::new(),
        },
        detail: FacetingDiagramDetail {
            shape: Some("Round".to_owned()),
            lw_ratio: Some("1.0".to_owned()),
            attached_files: vec![file(file_name, bytes)],
            diagram_image_data: Some(vec![1, 2, 3]),
            ..FacetingDiagramDetail::default()
        },
        derived_from_entry_id: None,
        source_stamp: None,
        extras: ImportedExtras::default(),
    }
}

fn stored(plan: ImportPlan) -> StoreImport {
    match plan {
        ImportPlan::Store(store) => *store,
        ImportPlan::Identical { .. } | ImportPlan::NoFreeName { .. } => {
            panic!("expected a store plan")
        }
    }
}

#[test]
fn a_failure_text_is_classified_by_the_exception_name() {
    assert_eq!(
        classify_error_text("QuotaExceededError: The quota has been exceeded."),
        StoreErrorKind::Quota
    );
    for text in [
        "IndexedDB is unavailable",
        "SecurityError: The operation is insecure.",
        "InvalidStateError: A mutation operation was attempted on a database that did not allow mutations.",
        "no window",
    ] {
        assert_eq!(
            classify_error_text(text),
            StoreErrorKind::Unavailable,
            "{text}"
        );
    }
    assert_eq!(
        classify_error_text("ConstraintError: key exists"),
        StoreErrorKind::Other
    );
    assert!(StoreError::from_text("QuotaExceededError: full").is_quota());
    assert!(!StoreError::from_text("DataError: bad key").is_quota());
}

#[test]
fn the_user_text_never_blames_the_open_design() {
    let quota = StoreError::from_text("QuotaExceededError: full").user_text();
    assert!(quota.contains("not affected"), "{quota}");
    let private = StoreError::from_text("IndexedDB is unavailable").user_text();
    assert!(private.contains("not affected"), "{private}");
}

#[test]
fn a_design_id_is_the_meta_id_when_valid_else_the_url_uuid() {
    assert_eq!(
        design_id_for(
            "local://a.asc",
            Some("886313E1-3B8A-5372-9B90-0C9AEE199E5D")
        ),
        ID_A
    );
    let by_url = design_id_for("local://a.asc", None);
    assert_eq!(by_url, catalogue_design_uuid("local://a.asc"));
    assert_eq!(by_url, design_id_for("local://a.asc", Some("not-a-uuid")));
    assert_ne!(by_url, design_id_for("local://b.asc", None));
    assert!(require_design_id("nope").is_err());
    assert_eq!(require_design_id(&format!(" {ID_A} ")).unwrap(), ID_A);
}

#[test]
fn side_keys_sort_by_variant_id_and_prefix_ranges_fence_one_design() {
    let one = side_key(ID_A, SideKind::Variant, Some(2));
    let ten = side_key(ID_A, SideKind::Variant, Some(10));
    assert!(one < ten, "zero padding keeps numeric order");
    assert_eq!(
        side_key(ID_A, SideKind::CutProgress, None),
        format!("{ID_A}/cut")
    );
    let (low, high) = design_prefix_bounds(ID_A);
    assert_eq!(
        (low.as_str(), high.as_str()),
        (&*format!("{ID_A}/"), &*format!("{ID_A}0"))
    );
    for key in [
        one.clone(),
        side_key(ID_A, SideKind::Lighting, None),
        side_key(ID_A, SideKind::CutProgress, None),
    ] {
        assert!(key >= low && key < high, "{key}");
    }
    let other = side_key(
        "00000000-0000-4000-8000-000000000000",
        SideKind::Lighting,
        None,
    );
    assert!(other < low || other >= high);
    assert!(
        ID_A < low.as_str(),
        "the bare design id is outside the range"
    );
    let (vlow, vhigh) = variant_prefix_bounds(ID_A);
    assert!(one >= vlow && one < vhigh);
    // The other kinds sort on either side of "variant" ("cut" and "lighting" come first), and
    // none of them is inside the variant range.
    for kind in [SideKind::CutProgress, SideKind::Lighting] {
        let key = side_key(ID_A, kind, None);
        assert!(key < vlow || key >= vhigh, "{key} is outside the variants");
    }
}

#[test]
fn a_planner_measure_lives_in_its_designs_planner_side_slot() {
    assert_eq!(SideKind::PlannerMeasure.name(), "planner");
    assert_eq!(
        side_key(ID_A, SideKind::PlannerMeasure, None),
        format!("{ID_A}/planner")
    );
}

#[test]
fn tags_are_trimmed_unique_and_sorted() {
    assert_eq!(
        normalize_tags(["  step ", "", "Brilliant", "step", "alpha"]),
        vec!["Brilliant", "alpha", "step"]
    );
}

#[test]
fn a_new_import_is_keyed_by_the_url_uuid_and_keeps_bytes_out_of_the_summary() {
    let mut p = parsed("round.asc", b"asc text");
    p.extras.tags = vec!["round".to_owned(), "round".to_owned()];
    p.extras.ignored = true;
    let store = stored(plan_import(
        p,
        None,
        None,
        &LocalNames::default(),
        1000.0,
        true,
    ));
    let entry = &store.entry;
    assert_eq!(entry.design_id, catalogue_design_uuid("local://round.asc"));
    assert_eq!(entry.item.id, 0);
    assert_eq!(entry.item.url, "local://round.asc");
    assert_eq!(entry.item.shape.as_deref(), Some("Round"));
    assert!(entry.item.ignored);
    assert_eq!(entry.tags, vec!["round"]);
    assert_eq!(entry.detail.attached_files, [] as [AttachedFile; 0]);
    assert!(entry.detail.diagram_image_data.is_none());
    assert_eq!(entry.design_file.as_deref(), Some("round.asc"));
    // The design file and the diagram image: the image's bytes are a row of their own.
    assert_eq!(store.attachments.len(), 2);
    assert!(!store.replaced);
    assert!(entry.is_local());
    assert_eq!((entry.added_ms, entry.updated_ms), (1000.0, 1000.0));
}

/// The diagram image the vault lifted out of a design file stays among the
/// entry's attachments, under the name the light detail keeps.
#[test]
fn a_stored_diagram_image_is_an_attachment_named_by_the_detail() {
    let mut p = parsed("round.psdd", b"design text");
    p.detail.diagram_image_name = Some("pic.png".to_owned());
    let store = stored(plan_import(
        p,
        None,
        None,
        &LocalNames::default(),
        1000.0,
        true,
    ));
    assert_eq!(
        store.entry.detail.diagram_image_name.as_deref(),
        Some("pic.png")
    );
    assert!(store.entry.detail.diagram_image_data.is_none());
    let image = store
        .attachments
        .iter()
        .find(|file| file.name == "pic.png")
        .expect("the image is an attachment");
    assert_eq!(image.content, [1, 2, 3]);
}

#[test]
fn the_meta_id_keys_a_new_import() {
    let store = stored(plan_import(
        parsed("a.asc", b"x"),
        Some(ID_A),
        None,
        &LocalNames::default(),
        5.0,
        true,
    ));
    assert_eq!(store.entry.design_id, ID_A);
}

#[test]
fn the_same_bytes_under_the_same_url_are_identical_and_other_bytes_replace() {
    let none = LocalNames::default();
    let first = stored(plan_import(
        parsed("round.asc", b"v1"),
        None,
        None,
        &none,
        10.0,
        true,
    ));
    let mut old = first.entry.clone();
    old.item.id = 7;
    old.tags = vec!["keep".to_owned()];
    old.detail.designer = Some("Typed By Hand".to_owned());
    let files = first.attachments;

    let same = plan_import(
        parsed("round.asc", b"v1"),
        None,
        Some((&old, &files)),
        &none,
        20.0,
        true,
    );
    assert!(matches!(same, ImportPlan::Identical { ref design_id } if *design_id == old.design_id));

    let again = stored(plan_import(
        parsed("round.asc", b"v1"),
        None,
        Some((&old, &files)),
        &none,
        20.0,
        false,
    ));
    assert!(again.replaced, "without skip_identical the row is replaced");

    let mut changed = parsed("round.asc", b"v2");
    changed.extras.tags = vec!["new".to_owned()];
    let replaced = stored(plan_import(
        changed,
        None,
        Some((&old, &files)),
        &none,
        30.0,
        true,
    ));
    let entry = &replaced.entry;
    assert!(replaced.replaced);
    assert_eq!(entry.design_id, old.design_id, "side data stays attached");
    assert_eq!(entry.item.id, 7);
    assert_eq!(entry.added_ms, 10.0);
    assert_eq!(entry.updated_ms, 30.0);
    assert_eq!(entry.tags, vec!["keep", "new"]);
    assert_eq!(entry.detail.designer.as_deref(), Some("Typed By Hand"));
    assert_eq!(replaced.attachments[0].content, b"v2");
}

#[test]
fn the_full_record_carries_the_detail_and_the_attachments() {
    let store = stored(plan_import(
        parsed("round.asc", b"x"),
        None,
        None,
        &LocalNames::default(),
        1.0,
        true,
    ));
    let mut entry = store.entry.clone();
    entry.hand_edits = FieldSet::TITLE;
    let record = entry.full_record(store.attachments);
    assert_eq!(record.url, "local://round.asc");
    assert_eq!(record.shape.as_deref(), Some("Round"));
    // The design file and the diagram image the import lifted out of it.
    assert_eq!(record.attached_files.len(), 2);
    assert_eq!(record.hand_edits, FieldSet::TITLE);
    assert_eq!(record.file_fields, entry.file_fields);
}

#[test]
fn refreshing_the_item_follows_the_detail_and_keeps_id_and_ignored() {
    let store = stored(plan_import(
        parsed("round.asc", b"x"),
        None,
        None,
        &LocalNames::default(),
        1.0,
        true,
    ));
    let mut entry = store.entry;
    entry.item.id = 4;
    entry.item.ignored = true;
    entry.detail.shape = Some("Oval".to_owned());
    entry.refresh_item();
    assert_eq!(entry.item.shape.as_deref(), Some("Oval"));
    assert_eq!((entry.item.id, entry.item.ignored), (4, true));
    assert_eq!(entry.item.url, "local://round.asc");
    assert_eq!(entry.item.title, "Round");
}

#[test]
fn an_entry_becomes_a_search_record_with_tags_ignored_and_seconds() {
    let mut p = parsed("round.asc", b"x");
    p.detail.refractive_index = Some("1.54".to_owned());
    p.detail.facets_count = Some("57".to_owned());
    p.extras.tags = vec!["Round".to_owned()];
    let mut entry = stored(plan_import(
        p,
        None,
        None,
        &LocalNames::default(),
        5000.0,
        true,
    ))
    .entry;
    entry.item.id = 9;
    entry.item.ignored = true;
    entry.updated_ms = 7500.0;
    let record = entry.search_record();
    assert_eq!(record.id, 9);
    assert_eq!(record.title, "Round");
    assert_eq!(record.url, "local://round.asc");
    assert_eq!(record.tags, vec!["Round"]);
    assert!(record.ignored);
    assert_eq!(record.refractive_index, Some(1.54));
    assert_eq!((record.created_at, record.updated_at), (Some(5), Some(7)));
    assert_eq!(ms_to_unix_seconds(-1.0), 0);
    assert_eq!(ms_to_unix_seconds(f64::NAN), 0);
}

#[test]
fn a_thumbnail_must_be_a_small_png() {
    let mut png = PNG_SIGNATURE.to_vec();
    png.extend_from_slice(&[0; 16]);
    assert!(check_thumbnail(&png).is_ok());
    assert!(check_thumbnail(&[]).is_err());
    assert!(check_thumbnail(b"GIF89a").is_err());
    let mut big = PNG_SIGNATURE.to_vec();
    big.resize(MAX_THUMBNAIL_BYTES + 1, 0);
    assert!(check_thumbnail(&big).is_err());
}

#[test]
fn a_new_variant_is_trimmed_and_refused_without_a_name_or_text() {
    let new = NewVariant {
        name: "  Deep pavilion ",
        parent_variant_id: Some(1),
        note: Some("  "),
        design_text: "[meta]",
        thumbnail_png: None,
        created_at: 99,
    };
    let record = VariantRecord::from_new(&new, 5).unwrap();
    assert_eq!(record.name, "Deep pavilion");
    assert_eq!(record.note, None);
    assert_eq!(record.variant_id, 5);
    let nameless = NewVariant { name: " ", ..new };
    assert!(VariantRecord::from_new(&nameless, 6).is_err());
    let empty = NewVariant {
        design_text: "",
        ..new
    };
    assert!(VariantRecord::from_new(&empty, 6).is_err());
    let variant = record.into_variant(ID_A);
    assert_eq!(variant.summary.design_uuid, ID_A);
    assert_eq!(variant.design_text, "[meta]");
}

#[test]
fn variant_summaries_are_in_id_order_and_a_missing_parent_reads_as_none() {
    let record = |variant_id, parent| VariantRecord {
        variant_id,
        name: format!("v{variant_id}"),
        parent_variant_id: parent,
        created_at: 0,
        note: None,
        design_text: "x".to_owned(),
    };
    let list = variant_summaries(
        ID_A,
        vec![record(3, Some(2)), record(2, Some(1)), record(1, None)],
    );
    assert_eq!(
        list.iter().map(|v| v.variant_id).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert_eq!(list[1].parent_variant_id, Some(1));
    assert_eq!(list[2].parent_variant_id, Some(2));
    let orphaned = variant_summaries(ID_A, vec![record(3, Some(2))]);
    assert_eq!(orphaned[0].parent_variant_id, None);
}

#[test]
fn marks_replace_by_step_key_and_remove_by_step_key() {
    let mark = |key: &str, signature: &str| CutProgressMark {
        step_key: key.to_owned(),
        step_signature: signature.to_owned(),
        done_at: 1,
    };
    let mut marks = Vec::new();
    apply_mark(&mut marks, &mark("P1", "a")).unwrap();
    apply_mark(&mut marks, &mark("P2", "b")).unwrap();
    apply_mark(&mut marks, &mark("P1", "c")).unwrap();
    assert_eq!(marks.len(), 2);
    assert_eq!(marks[0].step_signature, "c");
    assert!(apply_mark(&mut marks, &mark(" ", "x")).is_err());
    assert!(remove_mark(&mut marks, "P1"));
    assert!(!remove_mark(&mut marks, "P1"));
    assert_eq!(marks.len(), 1);
}

#[test]
fn records_round_trip_through_json() {
    let store = stored(plan_import(
        parsed("round.asc", b"x"),
        None,
        None,
        &LocalNames::default(),
        1.0,
        true,
    ));
    let mut entry = store.entry;
    entry.hand_edits = FieldSet::TITLE.with(FieldSet::SHAPE);
    let json = serde_json::to_string(&entry).unwrap();
    let back: LibraryEntry = serde_json::from_str(&json).unwrap();
    assert_eq!(back.design_id, entry.design_id);
    assert_eq!(back.item.shape, entry.item.shape);
    assert_eq!(back.version, RECORD_VERSION);
    assert_eq!(back.hand_edits, entry.hand_edits);
    assert_eq!(back.file_fields, entry.file_fields);
    // An entry stored before the two sets existed reads with both empty.
    let mut old: serde_json::Value = serde_json::from_str(&json).unwrap();
    let object = old.as_object_mut().expect("an entry is an object");
    object.remove("hand_edits");
    object.remove("file_fields");
    let read: LibraryEntry = serde_json::from_value(old).unwrap();
    assert_eq!(
        (read.hand_edits, read.file_fields),
        (FieldSet::EMPTY, FieldSet::EMPTY)
    );
    let lighting = LightingRecord {
        preset_name: "Studio".to_owned(),
        settings_json: "{}".to_owned(),
        updated_at: 3,
    };
    let json = serde_json::to_string(&lighting).unwrap();
    assert_eq!(
        serde_json::from_str::<LightingRecord>(&json).unwrap(),
        lighting
    );
    let value: DesignLighting = lighting.into();
    assert_eq!(value.preset_name, "Studio");
}

#[test]
fn the_storage_estimate_reports_the_used_share() {
    let estimate = StorageEstimate {
        usage_bytes: 95.0,
        quota_bytes: 100.0,
    };
    assert!(estimate.is_nearly_full());
    assert_eq!(estimate.bytes_free(), 5.0);
    let unknown = StorageEstimate {
        usage_bytes: 50.0,
        quota_bytes: 0.0,
    };
    assert_eq!(unknown.fraction_used(), 0.0);
    assert!(!unknown.is_nearly_full());
}

/// A cutting schedule that parses, headed `title`, with refractive index `ri`.
fn asc_text(title: &str, ri: &str) -> String {
    format!(
        "GemCad 5.0\ng 96 0.0\ny 6 y\nI {ri}\nH {title}\n\
         a -41.000000 0.64991234 92 n 1 84 76 68 60\na 41.000000 0.5 92 n T\n"
    )
}

/// `file_name` read by the vault's importer, the way the page reads a picked file.
fn imported(file_name: &str, text: &str) -> ImportedAsc {
    import_bytes(
        file_name,
        ImportKind::Asc,
        text.as_bytes(),
        None,
        |_| {},
        |_| {},
    )
    .unwrap_or_else(|failure| panic!("{failure}"))
    .parsed
}

/// The library's names after `entries` were stored.
fn names_of(entries: &[&LibraryEntry]) -> LocalNames {
    LocalNames::of_entries(entries.iter().copied())
}

#[test]
fn names_that_differ_in_case_or_accent_form_are_one_name() {
    let mut round = stored(plan_import(
        parsed("Round.asc", b"x"),
        None,
        None,
        &LocalNames::default(),
        1.0,
        true,
    ))
    .entry;
    let mut names = names_of(&[&round]);
    assert!(names.is_taken("round.ASC"));
    assert_eq!(
        names.design_id_of("ROUND.asc"),
        Some(round.design_id.as_str())
    );
    assert!(!names.is_taken("round (2).asc"));
    // The entry takes another name: the old one is free again.
    round.item.url = local_url("oval.asc");
    names.record(&round);
    assert!(!names.is_taken("round.asc"));
    assert!(names.is_taken("Oval.asc"));
    let accent = |text: &str| {
        let mut entry = round.clone();
        entry.design_id = ID_A.to_owned();
        entry.item.url = local_url(text);
        names_of(&[&entry])
    };
    assert!(accent("Caf\u{e9}.asc").is_taken("Cafe\u{301}.asc"));
}

#[test]
fn another_design_under_a_taken_name_is_stored_beside_the_first() {
    let none = LocalNames::default();
    let first = stored(plan_import(
        imported("round.asc", &asc_text("Round", "1.54")),
        None,
        None,
        &none,
        10.0,
        true,
    ));
    let names = names_of(&[&first.entry]);

    // The same design edited, under the name in another letter case: it replaces the entry.
    let edited = stored(plan_import(
        imported("ROUND.asc", &asc_text("Round", "1.76")),
        None,
        Some((&first.entry, &first.attachments)),
        &names,
        20.0,
        true,
    ));
    assert!(edited.replaced);
    assert_eq!(edited.renamed_to, None);
    assert_eq!(edited.entry.design_id, first.entry.design_id);

    // A file with another title under the same name is another design: a new entry under a
    // numbered name, the first entry untouched.
    let other = stored(plan_import(
        imported("round.asc", &asc_text("Oval", "1.54")),
        None,
        Some((&first.entry, &first.attachments)),
        &names,
        30.0,
        true,
    ));
    assert!(!other.replaced);
    assert_eq!(other.renamed_to.as_deref(), Some("round (2).asc"));
    assert_eq!(other.entry.item.url, "local://round (2).asc");
    assert_eq!(other.entry.design_file.as_deref(), Some("round (2).asc"));
    assert_eq!(other.attachments[0].name, "round (2).asc");
    assert_ne!(other.entry.design_id, first.entry.design_id);
    assert_eq!(other.entry.item.id, 0, "a new entry gets its own number");
    assert_eq!(other.entry.hand_edits, FieldSet::EMPTY);

    // With the second stored, a third design takes the next number.
    let names = names_of(&[&first.entry, &other.entry]);
    let third = stored(plan_import(
        imported("round.asc", &asc_text("Heart", "1.54")),
        None,
        Some((&first.entry, &first.attachments)),
        &names,
        40.0,
        true,
    ));
    assert_eq!(third.renamed_to.as_deref(), Some("round (3).asc"));
}

/// Importing two same-named different designs a second time leaves two entries: the
/// second file is settled against its own numbered entry, and an edited copy replaces that entry
/// under its own name.
#[test]
fn importing_two_same_named_designs_again_leaves_two_entries() {
    let none = LocalNames::default();
    let text_a = asc_text("Round", "1.54");
    let text_b = asc_text("Oval", "1.54");
    let first = stored(plan_import(
        imported("round.asc", &text_a),
        None,
        None,
        &none,
        1.0,
        true,
    ));
    let second = stored(plan_import(
        imported("round.asc", &text_b),
        None,
        Some((&first.entry, &first.attachments)),
        &names_of(&[&first.entry]),
        2.0,
        true,
    ));
    assert_eq!(second.renamed_to.as_deref(), Some("round (2).asc"));
    let names = names_of(&[&first.entry, &second.entry]);
    assert_eq!(
        names.family("round.asc"),
        [
            first.entry.design_id.as_str(),
            second.entry.design_id.as_str()
        ]
    );
    let family = [
        (&first.entry, first.attachments.as_slice()),
        (&second.entry, second.attachments.as_slice()),
    ];

    let again = plan_import_among(
        imported("round.asc", &text_b),
        None,
        &family,
        &names,
        3.0,
        true,
    );
    assert!(
        matches!(&again, ImportPlan::Identical { design_id } if *design_id == second.entry.design_id),
        "found in its numbered entry, not stored as `round (3).asc`: {again:?}"
    );

    let edited = stored(plan_import_among(
        imported("round.asc", &asc_text("Oval", "1.76")),
        None,
        &family,
        &names,
        4.0,
        true,
    ));
    assert!(edited.replaced);
    assert_eq!(edited.renamed_to, None);
    assert_eq!(edited.entry.design_id, second.entry.design_id);
    assert_eq!(edited.entry.item.url, "local://round (2).asc");
}

#[test]
fn a_design_found_by_its_id_whose_name_another_entry_holds_takes_a_numbered_name() {
    let none = LocalNames::default();
    let a = stored(plan_import(
        imported("a.asc", &asc_text("Round", "1.54")),
        Some(ID_A),
        None,
        &none,
        1.0,
        true,
    ));
    let b = stored(plan_import(
        imported("b.asc", &asc_text("Oval", "1.54")),
        None,
        None,
        &none,
        2.0,
        true,
    ));
    let names = names_of(&[&a.entry, &b.entry]);
    // A's design again, now from a file named like B: the entry of A is replaced, and the file
    // does not take B's name.
    let planned = stored(plan_import(
        imported("b.asc", &asc_text("Round", "1.76")),
        Some(ID_A),
        Some((&a.entry, &a.attachments)),
        &names,
        3.0,
        true,
    ));
    assert!(planned.replaced);
    assert_eq!(planned.entry.design_id, ID_A);
    assert_eq!(planned.entry.item.url, "local://b (2).asc");
    assert_eq!(planned.renamed_to.as_deref(), Some("b (2).asc"));
}

#[test]
fn a_hand_edited_field_survives_a_re_import_and_the_file_fields_are_kept() {
    let none = LocalNames::default();
    let first = stored(plan_import(
        imported("round.asc", &asc_text("Round", "1.54")),
        None,
        None,
        &none,
        1.0,
        true,
    ));
    assert!(first.entry.file_fields.contains(FieldSet::TITLE));
    assert!(first.entry.file_fields.contains(FieldSet::REFRACTIVE_INDEX));
    assert!(!first.entry.file_fields.contains(FieldSet::DESIGNER));
    let mut old = first.entry.clone();
    old.item.title = "My Round".to_owned();
    old.detail.shape = Some("Hand shape".to_owned());
    old.hand_edits = FieldSet::TITLE.with(FieldSet::SHAPE);

    let again = stored(plan_import(
        imported("round.asc", &asc_text("Round", "1.76")),
        None,
        Some((&old, &first.attachments)),
        &names_of(&[&old]),
        2.0,
        true,
    ));
    assert!(again.replaced);
    assert_eq!(again.entry.item.title, "My Round");
    assert_eq!(again.entry.detail.shape.as_deref(), Some("Hand shape"));
    let index = again
        .entry
        .detail
        .refractive_index
        .as_deref()
        .and_then(|text| text.trim().parse::<f64>().ok());
    assert_eq!(
        index,
        Some(1.76),
        "a field the owner left alone follows the file"
    );
    assert_eq!(again.entry.hand_edits, old.hand_edits);
}
