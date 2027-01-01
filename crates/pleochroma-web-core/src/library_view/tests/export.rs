//! Opening and exporting a library entry, thumbnails, the import notice and the storage line.

use super::*;

#[test]
fn an_entry_opens_from_a_design_file_then_a_gcs_then_an_asc() {
    let a = file("a.asc", b"x");
    let gcs = file("a.gcs", b"x");
    let gem = file("a.gem", b"x");
    let native = file("b.psdd", b"x");
    let pdf = file("notes.pdf", b"x");
    let pick = |files: &[AttachedFile]| open_candidate(files).map(|f| f.name.clone());
    assert_eq!(
        pick(&[a.clone(), gcs.clone(), native]).as_deref(),
        Some("b.psdd")
    );
    assert_eq!(
        pick(&[a.clone(), gcs, pdf.clone()]).as_deref(),
        Some("a.gcs")
    );
    assert_eq!(pick(&[gem.clone(), a]).as_deref(), Some("a.asc"));
    assert_eq!(pick(&[gem]).as_deref(), Some("a.gem"));
    assert_eq!(pick(&[pdf]), None);
    assert_eq!(pick(&[]), None);
}

#[test]
fn an_asc_entry_exports_as_an_psdd_carrying_the_library_metadata() {
    let (mut entry, files) = stored("trichecker.asc", "Round Brilliant", 1, "Round", 96);
    entry.tags = vec!["gift".to_owned()];
    entry.detail.designer = Some("Capps, Jerry".to_owned());
    entry.item.ignored = true;
    let exported = export_psdd(&entry, &files, NOW).unwrap();
    assert_eq!(exported.file_name, "trichecker.psdd");
    let loaded = design_from_str(&exported.text).unwrap();
    assert_ne!(loaded.design.tiers, [] as [ConstraintTier; 0]);
    assert_eq!(loaded.metadata.id, entry.design_id);
    assert_eq!(loaded.metadata.title, "Round Brilliant");
    assert_eq!(loaded.metadata.designer, "Capps, Jerry");
    assert_eq!(loaded.metadata.tags, ["gift"]);
    assert!(loaded.metadata.ignored);
    assert_eq!(loaded.metadata.modified_at, NOW);
    assert_ne!(loaded.metadata.created_at, "");
}

#[test]
fn an_psdd_entry_exports_with_its_file_kept_and_its_edits_written() {
    let (mut entry, files) = stored("trichecker.asc", "Round Brilliant", 1, "Round", 96);
    entry.tags = vec!["gift".to_owned()];
    let first = export_psdd(&entry, &files, NOW).unwrap();

    // Import the exported file as a design file, edit it in the library, export again.
    let imported = import_bytes(
        &first.file_name,
        ImportKind::Design,
        first.text.as_bytes(),
        None,
        |_| {},
        |_| {},
    )
    .unwrap_or_else(|failure| panic!("{failure}"));
    let meta_id = design_from_str(&first.text).unwrap().metadata.id;
    let planned = plan_import(
        imported.parsed,
        Some(meta_id.as_str()),
        None,
        &LocalNames::default(),
        5.0e12,
        true,
    );
    let ImportPlan::Store(store) = planned else {
        panic!("a new import is stored");
    };
    let mut second = store.entry;
    assert_eq!(second.design_id, entry.design_id);
    assert_eq!(second.tags, ["gift"], "tags travel inside the file");
    second.item.title = "Edited In The Library".to_owned();
    let later = "2026-10-27T08:00:00Z";
    let again = export_psdd(&second, &store.attachments, later).unwrap();
    assert_eq!(again.file_name, "trichecker.psdd");
    let loaded = design_from_str(&again.text).unwrap();
    assert_eq!(loaded.metadata.title, "Edited In The Library");
    assert_eq!(loaded.metadata.tags, ["gift"]);
    assert_eq!(loaded.metadata.modified_at, later);
    let first_meta = design_from_str(&first.text).unwrap().metadata;
    assert_eq!(
        loaded.metadata.created_at, first_meta.created_at,
        "the creation time is kept"
    );
}

/// An import stores a design file without the attachments its row holds as files
/// of their own, so the export assembles the whole file again and keeps the PDF.
#[test]
fn an_exported_psdd_keeps_the_pdf_the_import_lifted_into_a_row() {
    use pleochroma_formats::native::design::{AttachmentBlob, AttachmentRole};

    let (entry, files) = stored("trichecker.asc", "Round Brilliant", 1, "Round", 96);
    let plain = export_psdd(&entry, &files, NOW).unwrap();
    let loaded = design_from_str(&plain.text).unwrap();
    let pdf = vec![b'%'; 4096];
    let blobs = [AttachmentBlob::new(
        "notes.pdf",
        AttachmentRole::Pdf,
        pdf.clone(),
    )];
    let with_pdf = design_to_string(
        &loaded.design,
        None,
        &DesignExtras {
            metadata: Some(&loaded.metadata),
            attachments: &blobs,
            ..DesignExtras::default()
        },
    )
    .unwrap();

    let imported = import_bytes(
        "trichecker.psdd",
        ImportKind::Design,
        with_pdf.as_bytes(),
        None,
        |_| {},
        |_| {},
    )
    .unwrap_or_else(|failure| panic!("{failure}"));
    let ImportPlan::Store(store) = plan_import(
        imported.parsed,
        Some(loaded.metadata.id.as_str()),
        None,
        &LocalNames::default(),
        5.0e12,
        true,
    ) else {
        panic!("a new import is stored");
    };
    let row = store
        .attachments
        .iter()
        .find(|f| f.name == "notes.pdf")
        .expect("the PDF is a file of its own in the row");
    assert_eq!(row.content, pdf);

    let exported = export_psdd(&store.entry, &store.attachments, NOW).unwrap();
    let whole = design_from_str(&exported.text).unwrap();
    let kept = whole
        .attachments
        .iter()
        .find(|blob| blob.name == "notes.pdf")
        .expect("the exported design file holds the PDF");
    assert_eq!(kept.data, pdf);
}

/// The diagram image of an imported design file is kept with the entry, and the
/// exported file carries it exactly once.
#[test]
fn an_exported_psdd_carries_the_diagram_image_once() {
    use pleochroma_formats::native::design::{AttachmentBlob, AttachmentRole};

    let (entry, files) = stored("trichecker.asc", "Round Brilliant", 1, "Round", 96);
    let plain = export_psdd(&entry, &files, NOW).unwrap();
    let loaded = design_from_str(&plain.text).unwrap();
    let picture = vec![7_u8; 300];
    let blobs = [AttachmentBlob::new(
        "diagram.png",
        AttachmentRole::DiagramImage,
        picture.clone(),
    )];
    let with_image = design_to_string(
        &loaded.design,
        None,
        &DesignExtras {
            metadata: Some(&loaded.metadata),
            attachments: &blobs,
            ..DesignExtras::default()
        },
    )
    .unwrap();
    let imported = import_bytes(
        "trichecker.psdd",
        ImportKind::Design,
        with_image.as_bytes(),
        None,
        |_| {},
        |_| {},
    )
    .unwrap_or_else(|failure| panic!("{failure}"));
    let ImportPlan::Store(store) = plan_import(
        imported.parsed,
        Some(loaded.metadata.id.as_str()),
        None,
        &LocalNames::default(),
        5.0e12,
        true,
    ) else {
        panic!("a new import is stored");
    };
    let name = store
        .entry
        .detail
        .diagram_image_name
        .clone()
        .expect("the detail names the image");
    let row = store
        .attachments
        .iter()
        .find(|f| f.name == name)
        .expect("the image bytes are kept in the entry's attachments");
    assert_eq!(row.content, picture);

    let exported = export_psdd(&store.entry, &store.attachments, NOW).unwrap();
    let whole = design_from_str(&exported.text).unwrap();
    let images: Vec<_> = whole
        .attachments
        .iter()
        .filter(|blob| blob.role == AttachmentRole::DiagramImage)
        .collect();
    assert_eq!(images.len(), 1, "the image is embedded once");
    assert_eq!(images[0].data, picture);
    assert_eq!(
        whole.attachments.len(),
        1,
        "and not again as a plain attachment"
    );
}

/// What the loader sets aside in a stored design file comes with the export; a whole file
/// exports without notes.
#[test]
fn an_export_carries_the_stored_files_load_notes() {
    let (entry, files) = stored("trichecker.asc", "Round Brilliant", 1, "Round", 96);
    let whole = export_psdd(&entry, &files, NOW).unwrap();
    assert_eq!(whole.notes, "");
    let damaged = format!(
        "{}\n[render_effects.inclusions]\npreset = \"Future Silk\"\ndensity = 0.5\n",
        whole.text
    );
    let stored_damaged = [file("trichecker.psdd", damaged.as_bytes())];
    let exported = export_psdd(&entry, &stored_damaged, NOW).unwrap();
    assert!(exported.notes.starts_with(" Notes: "), "{}", exported.notes);
    assert!(exported.notes.contains("Future Silk"), "{}", exported.notes);
}

#[test]
fn an_entry_without_a_design_file_cannot_be_exported() {
    let (entry, _) = stored("trichecker.asc", "Round Brilliant", 1, "Round", 96);
    let error = export_psdd(&entry, &[file("notes.pdf", b"%PDF")], NOW).unwrap_err();
    assert!(error.contains("no design file"), "{error}");
}

#[test]
fn the_meta_id_of_a_design_file_keys_its_entry() {
    let (entry, files) = stored("trichecker.asc", "Round Brilliant", 1, "Round", 96);
    let exported = export_psdd(&entry, &files, NOW).unwrap();
    assert_eq!(
        meta_id_of(&exported.file_name, exported.text.as_bytes()).as_deref(),
        Some(entry.design_id.as_str())
    );
    assert_eq!(meta_id_of("trichecker.asc", exported.text.as_bytes()), None);
    assert_eq!(meta_id_of("broken.psdd", b"not a design"), None);
    assert_eq!(meta_id_of("broken.psdd", &[0xff, 0xfe]), None);
}

#[test]
fn a_thumbnail_stamp_follows_the_file_bytes() {
    assert_eq!(thumbnail_stamp(b"abc"), thumbnail_stamp(b"abc"));
    assert_ne!(thumbnail_stamp(b"abc"), thumbnail_stamp(b"abd"));
    assert!(thumbnail_stamp(b"abc").starts_with("t1:"));
}

#[test]
fn the_import_notice_counts_what_happened() {
    let mut report = ImportReport::default();
    assert!(report.is_empty());
    assert_eq!(report.summary(), "Nothing to import.");
    report.added = 2;
    report.updated = 1;
    report.identical = 1;
    assert_eq!(
        report.summary(),
        "Imported 3 designs (1 replaced an earlier copy). 1 file already in the library."
    );
    assert_eq!(report.severity(), Severity::Success);
    report.unmeasured = 2;
    assert_eq!(report.severity(), Severity::Warning);
    assert!(
        report
            .summary()
            .contains("2 designs are too large to measure")
    );
}

#[test]
fn the_import_notice_says_which_files_were_kept_under_a_numbered_name() {
    let mut report = ImportReport {
        added: 1,
        ..ImportReport::default()
    };
    assert!(!report.summary().contains("numbered"));
    report
        .renamed
        .push(("round.asc".to_owned(), "round (2).asc".to_owned()));
    let text = report.summary();
    assert!(text.contains("1 file kept under a numbered name"), "{text}");
    assert!(text.contains("round.asc as round (2).asc"), "{text}");
    assert_eq!(report.severity(), Severity::Success);
}

#[test]
fn the_import_notice_names_a_few_failures_and_counts_the_rest() {
    let mut report = ImportReport::default();
    for n in 1..=5 {
        report
            .failed
            .push((format!("bad{n}.asc"), "cannot be read".to_owned()));
    }
    assert_eq!(report.severity(), Severity::Error);
    let text = report.summary();
    assert!(text.starts_with("5 files could not be imported: bad1.asc (cannot be read)"));
    assert!(text.contains("and 2 more."), "{text}");
    assert!(!text.contains("bad4.asc"), "{text}");
    report.added = 1;
    assert_eq!(report.severity(), Severity::Warning);
    report.failed.clear();
    report.out_of_space = true;
    assert_eq!(report.severity(), Severity::Warning);
    assert!(report.summary().contains("storage for this site is full"));
    report.added = 0;
    assert_eq!(report.severity(), Severity::Error);
}

#[test]
fn the_storage_line_says_how_much_of_the_quota_is_used() {
    assert_eq!(human_bytes(512.0), "512 B");
    assert_eq!(human_bytes(2048.0), "2 KB");
    assert_eq!(human_bytes(3.5 * 1024.0 * 1024.0), "3.5 MB");
    assert_eq!(human_bytes(2.0 * 1024.0 * 1024.0 * 1024.0), "2.0 GB");
    assert_eq!(human_bytes(f64::NAN), "0 B");
    assert_eq!(storage_line(1, 0, None), "1 design");
    let estimate = StorageEstimate {
        usage_bytes: 1024.0 * 1024.0,
        quota_bytes: 10.0 * 1024.0 * 1024.0,
    };
    assert_eq!(
        storage_line(12, 0, Some(estimate)),
        "12 designs \u{b7} 1.0 MB of 10.0 MB used"
    );
    let full = StorageEstimate {
        usage_bytes: 95.0,
        quota_bytes: 100.0,
    };
    assert!(storage_line(2, 1, Some(full)).contains("nearly full"));
    assert!(storage_line(2, 1, Some(full)).contains("1 stored in a newer format"));
    let unknown = StorageEstimate {
        usage_bytes: 5.0,
        quota_bytes: 0.0,
    };
    assert_eq!(storage_line(2, 0, Some(unknown)), "2 designs");
}

#[test]
fn an_id_filter_keeps_only_those_designs() {
    let entries = vec![
        stored("round.asc", "Round Brilliant", 1, "Round", 96).0,
        stored("oval.asc", "Oval Step", 2, "Oval", 64).0,
        stored("heart.asc", "Heart Fancy", 3, "Heart", 96).0,
    ];
    let result = run_query(
        &entries,
        &LibraryQuery {
            id_filter: Some(vec![2]),
            ..LibraryQuery::default()
        },
    );
    assert_eq!(result.indexes, vec![1]);
    assert_eq!(result.total, 1);
    assert_eq!(titles(&entries, &result), ["Oval Step"]);
}
