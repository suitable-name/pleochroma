//! What a stored design file holds after the import of a design file.

use super::{
    tests::{design_file_of, sample_tier},
    *,
};
use pleochroma_formats::native::design::MAX_ATTACHMENT_BYTES;

/// The text of a one-tier design file carrying `blobs`.
fn text_with(blobs: &[AttachmentBlob]) -> String {
    let file = design_file_of(vec![sample_tier("P1", -41.0)]).with_attachments(blobs);
    design::to_string(&file).expect("serializes")
}

/// A stored design file holds no payload its row holds as a file of its own. The
/// import keeps the document (tables, `[meta]`, render state) and drops the attachment, which the
/// row stores once, decoded.
#[test]
fn a_stored_design_file_holds_no_payload_its_row_holds() {
    let pdf = vec![b'%'; 4096];
    let text = text_with(&[AttachmentBlob::new(
        "big.pdf",
        AttachmentRole::Pdf,
        pdf.clone(),
    )]);
    let imported = import_native_design("big.psdd", text.as_bytes()).expect("imports");

    let files = &imported.detail.attached_files;
    assert_eq!(files.len(), 2, "the design file and its one attachment");
    assert_eq!(files[0].name, "big.psdd");
    assert_eq!(files[1].name, "big.pdf");
    assert_eq!(files[1].content, pdf, "the attachment decoded");
    assert!(files[0].content.len() < 4096, "the payload is gone");

    let stored = design::parse_structure(std::str::from_utf8(&files[0].content).unwrap())
        .expect("the stored file reads");
    assert_eq!(stored.attachments, [] as [_; 0]);
    let mut original = design::parse_structure(&text).expect("reads");
    original.attachments.clear();
    assert_eq!(stored, original, "nothing but the attachments is dropped");
    assert_eq!(
        extras_of_bytes(&files[0].content).map(|extras| (extras.frosting, extras.tags)),
        extras_of_bytes(text.as_bytes()).map(|extras| (extras.frosting, extras.tags)),
        "the render state is read from the stored file as from the original"
    );
}

/// An attachment the row does not hold stays in the stored file. The row lifts
/// the first `.asc` only, so the second one is kept inline, and nothing is lost.
#[test]
fn an_attachment_the_row_does_not_hold_stays_in_the_stored_file() {
    let text = text_with(&[
        AttachmentBlob::new("a.asc", AttachmentRole::Asc, b"first".to_vec()),
        AttachmentBlob::new("b.asc", AttachmentRole::Asc, b"second".to_vec()),
    ]);
    let imported = import_native_design("two.psdd", text.as_bytes()).expect("imports");

    let files = &imported.detail.attached_files;
    let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        ["two.psdd", "a.asc"],
        "only the first .asc is lifted"
    );
    let (stored, blobs) =
        design::parse_verified(std::str::from_utf8(&files[0].content).unwrap()).expect("reads");
    assert_eq!(stored.attachments.len(), 1);
    assert_eq!(blobs[0].name, "b.asc");
    assert_eq!(blobs[0].data, b"second");
}

/// `store_design_files` is idempotent: the first call strips the file and lifts its
/// attachments, the second finds nothing to do and leaves the detail byte-identical, also when a
/// payload the row cannot hold (a second `.asc`) stays inline.
#[test]
fn store_design_files_is_idempotent() {
    let text = text_with(&[
        AttachmentBlob::new("big.pdf", AttachmentRole::Pdf, vec![b'%'; 2048]),
        AttachmentBlob::new("a.asc", AttachmentRole::Asc, b"first".to_vec()),
        AttachmentBlob::new("b.asc", AttachmentRole::Asc, b"second".to_vec()),
        AttachmentBlob::new("pic.png", AttachmentRole::DiagramImage, vec![1, 2, 3]),
    ]);
    let mut detail = FacetingDiagramDetail {
        attached_files: vec![AttachedFile {
            name: "w.psdd".to_string(),
            url: String::new(),
            content: text.into_bytes(),
        }],
        ..FacetingDiagramDetail::default()
    };
    assert!(store_design_files(&mut detail), "the first call changes it");
    let once = detail.clone();
    assert!(!store_design_files(&mut detail), "the second finds nothing");
    assert_eq!(detail.attached_files.len(), once.attached_files.len());
    for (now, before) in detail.attached_files.iter().zip(&once.attached_files) {
        assert_eq!((&now.name, &now.content), (&before.name, &before.content));
    }
    assert_eq!(detail.diagram_image_data, once.diagram_image_data);
    assert_eq!(detail.diagram_image_name, once.diagram_image_name);
}

/// The stored document and the rows assemble to the complete file again: the
/// attachments are back and the document equals the original's. Past the format's budget the
/// assembly is refused.
#[test]
fn assembled_design_file_restores_the_attachments() {
    let pdf = vec![b'%'; 4096];
    let text = text_with(&[
        AttachmentBlob::new("big.pdf", AttachmentRole::Pdf, pdf.clone()),
        AttachmentBlob::new("pic.png", AttachmentRole::DiagramImage, vec![1, 2, 3]),
    ]);
    let imported = import_native_design("big.psdd", text.as_bytes()).expect("imports");
    let detail = &imported.detail;
    let image = detail
        .diagram_image_name
        .as_deref()
        .zip(detail.diagram_image_data.as_deref());

    let whole = assembled_design_file(
        &detail.attached_files[0].content,
        &detail.attached_files,
        image,
    )
    .expect("assembles");
    let (file, blobs) = design::parse_verified(&whole).expect("the whole file reads");
    let names: Vec<&str> = blobs.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["big.pdf", "pic.png"]);
    assert_eq!(blobs[0].data, pdf);
    let mut original = design::parse_structure(&text).expect("reads");
    let mut assembled = file;
    original.attachments.clear();
    assembled.attachments.clear();
    assert_eq!(assembled, original);

    let big = AttachedFile {
        name: "huge.bin".to_string(),
        url: String::new(),
        content: vec![0; usize::try_from(MAX_ATTACHMENT_BYTES).unwrap() + 1],
    };
    let mut files = detail.attached_files.clone();
    files.push(big);
    assert!(matches!(
        assembled_design_file(&files[0].content, &files, image),
        Err(AssembleError::TooLarge { .. })
    ));
}
