//! `FetchAttachment` of a stored design file: the library keeps a `.psdd` without the
//! attachments its row holds as files of their own, and serves the complete file.

use crate::serve::library::{handle_request, handlers};
use pleochroma_formats::native::{
    MaterialTable, NativeMeetConstraint, NativePreformShape, PreformTable, TierTable,
    design::{self, AttachmentBlob, AttachmentRole, DesignFile, ScheduleTable},
};
use pleochroma_net::library::{LibraryRequest, LibraryResponse};
use pleochroma_vault::{db::sqlite::Database, local::import_native_design};

/// The text of a one-tier design file carrying `blobs`.
fn design_text(blobs: &[AttachmentBlob]) -> String {
    let mut tier = TierTable::new(
        "P1",
        NativeMeetConstraint::ScaleReference { mast: 0.5 },
        Vec::new(),
    );
    tier.angle_deg = Some(-41.0);
    tier.indices = Some(vec![0.0, 24.0, 48.0, 72.0]);
    let schedule = ScheduleTable {
        gemcad_version: "5.0".to_string(),
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 4,
        mirror: true,
        refractive_index: 1.54,
        headers: vec!["Stand-alone Brilliant".to_string()],
        footnotes: Vec::new(),
        unknown: std::iter::empty().collect(),
    };
    let file = DesignFile::new(
        PreformTable::new(NativePreformShape::Block, 1.0, 1.0, 2.0),
        MaterialTable::new(None, None, None),
        schedule,
        None,
        vec![tier],
    )
    .with_attachments(blobs);
    design::to_string(&file).expect("serializes")
}

/// A library holding the import of `big.psdd` with a `pdf`-byte `big.pdf`: the stored design file
/// holds no PDF, the row does. Returns the id of the stored `.psdd` attachment and its stored
/// size.
fn library_with_stored_design_file(pdf: &[u8]) -> (Database, i64, u64) {
    let text = design_text(&[AttachmentBlob::new(
        "big.pdf",
        AttachmentRole::Pdf,
        pdf.to_vec(),
    )]);
    let imported = import_native_design("big.psdd", text.as_bytes()).expect("imports");
    let db = Database::new(Some(":memory:")).unwrap();
    let entry_id = db
        .save_design(&imported.entry, &imported.detail, "local-import")
        .unwrap();
    let LibraryResponse::Design(record) =
        handle_request(&LibraryRequest::FetchDesign { entry_id }, &db)
    else {
        panic!("expected Design");
    };
    let stored = record
        .attachments
        .iter()
        .find(|file| file.name == "big.psdd")
        .expect("the design file is attached");
    assert!(stored.size < 4096, "the stored file holds no PDF payload");
    (db, stored.id, stored.size)
}

/// `FetchAttachment` of a stored `.psdd` serves the complete file, with the PDF the
/// row holds, not the stored document without the attachment.
#[test]
fn fetching_a_stored_design_file_serves_it_complete() {
    let pdf = vec![b'%'; 4096];
    let (db, id, _) = library_with_stored_design_file(&pdf);
    let response = handle_request(&LibraryRequest::FetchAttachment { attachment_id: id }, &db);
    let LibraryResponse::Attachment { name, content } = response else {
        panic!("expected Attachment, got {response:?}");
    };
    assert_eq!(name, "big.psdd");
    let text = String::from_utf8(content).expect("a design file is text");
    let (_, blobs) = design::parse_verified(&text).expect("the served file reads");
    let names: Vec<&str> = blobs.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["big.pdf"]);
    assert_eq!(blobs[0].data, pdf);
}

/// The limit of one reply applies to the assembled file, not to the stored one: a
/// design file that is small as stored but large with its PDF is refused with an error naming
/// the assembled size, and served at that size.
#[test]
fn the_reply_limit_judges_the_assembled_design_file() {
    let pdf = vec![b'%'; 4096];
    let (db, id, stored_size) = library_with_stored_design_file(&pdf);
    let LibraryResponse::Attachment { content, .. } =
        handlers::fetch_attachment_within(&db, id, u64::MAX)
    else {
        panic!("expected Attachment");
    };
    let whole = u64::try_from(content.len()).unwrap();
    assert!(whole > stored_size, "the assembled file is the larger one");

    let LibraryResponse::Error(error) = handlers::fetch_attachment_within(&db, id, whole - 1)
    else {
        panic!("a file over the limit is refused");
    };
    assert!(
        error.message.contains(&whole.to_string()),
        "{}",
        error.message
    );
    assert!(matches!(
        handlers::fetch_attachment_within(&db, id, whole),
        LibraryResponse::Attachment { .. }
    ));
}
