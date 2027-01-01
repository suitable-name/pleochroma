//! The web library's round trip of attachment entries that state more than this build reads.

use super::*;
use pleochroma_formats::native::design::{self, AttachmentBlob, AttachmentRole};

/// A design file with two entries whose names coincide once portable, each with a role and key
/// this build does not know, and one plain PDF.
fn future_file(loaded: &pleochroma_cut_core::native::LoadedDesign) -> String {
    let blobs = [
        AttachmentBlob::new("p0.bin", AttachmentRole::Other, b"first".to_vec()),
        AttachmentBlob::new("p1.bin", AttachmentRole::Other, b"second".to_vec()),
        AttachmentBlob::new("notes.pdf", AttachmentRole::Pdf, b"notes".to_vec()),
    ];
    let written = design_to_string(
        &loaded.design,
        None,
        &DesignExtras {
            metadata: Some(&loaded.metadata),
            attachments: &blobs,
            ..DesignExtras::default()
        },
    )
    .unwrap();
    assert_eq!(written.matches("role = \"other\"").count(), 2, "{written}");
    written
        .replacen("role = \"other\"", "role = \"hologram\"\nfuture_key = 1", 1)
        .replacen("role = \"other\"", "role = \"lidar\"\nfuture_key = 2", 1)
        .replacen("name = \"p0.bin\"", "name = \"a:b\"", 1)
        .replacen("name = \"p1.bin\"", "name = \"a_b\"", 1)
}

/// Fails when the import or the export of the web library
/// drops an unknown role and key, or gives them to the payload that holds the old name. The
/// PDF states none and gains none.
#[test]
fn unknown_roles_and_keys_follow_their_bytes_through_import_and_export() {
    let (entry, files) = stored("trichecker.asc", "Round Brilliant", 1, "Round", 96);
    let plain = export_psdd(&entry, &files, NOW).unwrap();
    let loaded = design_from_str(&plain.text).unwrap();
    let future = future_file(&loaded);

    let imported = import_bytes(
        "trichecker.psdd",
        ImportKind::Design,
        future.as_bytes(),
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
    let exported = export_psdd(&store.entry, &store.attachments, NOW).unwrap();

    let (file, got) = design::parse_verified(&exported.text).unwrap();
    assert_eq!(got.len(), 3);
    for (name, data, role, key) in [
        (
            "a_b (2)",
            b"first".as_slice(),
            Some("\"hologram\""),
            Some("1"),
        ),
        ("a_b", b"second".as_slice(), Some("\"lidar\""), Some("2")),
        ("notes.pdf", b"notes".as_slice(), None, None),
    ] {
        let table = file
            .attachments
            .iter()
            .find(|table| table.name == name)
            .unwrap_or_else(|| panic!("no attachment {name}"));
        let role_read = table.unknown.get("role").map(ToString::to_string);
        assert_eq!(role_read.as_deref(), role, "{name}");
        let key_read = table.unknown.get("future_key").map(ToString::to_string);
        assert_eq!(key_read.as_deref(), key, "{name}");
        let blob = got.iter().find(|blob| blob.name == name).unwrap();
        assert_eq!(blob.data, data, "{name}");
    }
}
