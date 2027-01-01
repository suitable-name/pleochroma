//! Attachments through the library: what an entry states stays with its bytes through export,
//! and row files whose names coincide once portable stay apart.

use super::{
    tests::{design_file_of, sample_tier},
    *,
};

/// The text of a one-tier design file carrying `blobs`.
fn text_with(blobs: &[AttachmentBlob]) -> String {
    let file = design_file_of(vec![sample_tier("P1", -41.0)]).with_attachments(blobs);
    design::to_string(&file).expect("serializes")
}

/// A design file whose one attachment states a role and a nested key this build does not know.
fn text_with_future_entry(name: &str, data: &[u8]) -> String {
    let blob = AttachmentBlob::new(name, AttachmentRole::Other, data.to_vec());
    let mut file = design_file_of(vec![sample_tier("P1", -41.0)]).with_attachments(&[blob]);
    let nested: toml::Table =
        std::iter::once(("depth".to_owned(), toml::Value::Integer(7))).collect();
    let unknown = &mut file.attachments[0].unknown;
    unknown.insert(
        "role".to_owned(),
        toml::Value::String("hologram".to_owned()),
    );
    unknown.insert("zz_future".to_owned(), toml::Value::Table(nested));
    design::to_string(&file).expect("serializes")
}

/// Fails unless the entry `name` of `text` holds `data` and the future role and key.
fn assert_future_entry(text: &str, name: &str, data: &[u8]) {
    let (file, blobs) = design::parse_verified(text).expect("reads");
    let table = file
        .attachments
        .iter()
        .find(|table| table.name == name)
        .unwrap_or_else(|| panic!("no attachment {name}"));
    let role = table.unknown.get("role").and_then(toml::Value::as_str);
    assert_eq!(role, Some("hologram"));
    let depth = table
        .unknown
        .get("zz_future")
        .and_then(|value| value.get("depth"))
        .and_then(toml::Value::as_integer);
    assert_eq!(depth, Some(7));
    let blob = blobs.iter().find(|blob| blob.name == name).expect("blob");
    assert_eq!(blob.data, data);
}

fn row_file(name: &str, url: &str, content: &[u8]) -> AttachedFile {
    AttachedFile {
        name: name.to_owned(),
        url: url.to_owned(),
        content: content.to_vec(),
    }
}

/// Fails when an export rebuilds the table of an untouched
/// attachment from its bytes, which drops the future role and key. An unrelated row file takes
/// over nothing, and a replacement of the bytes takes over nothing.
#[test]
fn an_export_keeps_what_a_surviving_entry_states() {
    let stored = text_with_future_entry("booklet.pdf", b"old bytes");

    let whole = assembled_design_file(stored.as_bytes(), &[], None).expect("assembles");
    assert_future_entry(&whole, "booklet.pdf", b"old bytes");

    let extra = [row_file("extra.txt", "", b"unrelated")];
    let whole = assembled_design_file(stored.as_bytes(), &extra, None).expect("assembles");
    assert_future_entry(&whole, "booklet.pdf", b"old bytes");
    let (file, _) = design::parse_verified(&whole).expect("reads");
    assert_eq!(file.attachments.len(), 2);
    let added = file.attachments.iter().find(|t| t.name == "extra.txt");
    assert!(added.expect("the row file is added").unknown.is_empty());

    let replacement = [row_file("booklet.pdf", "", b"new bytes")];
    let whole = assembled_design_file(stored.as_bytes(), &replacement, None).expect("assembles");
    let (file, blobs) = design::parse_verified(&whole).expect("reads");
    assert_eq!(blobs.len(), 1);
    assert_eq!(blobs[0].data, b"new bytes");
    assert_eq!(blobs[0].role, AttachmentRole::Pdf);
    assert!(file.attachments[0].unknown.is_empty());
}

/// Fails when the import strips an entry that states more than the row can
/// give back (an unknown role and key, or a role that the name does not imply), so the export
/// of the imported design loses it.
#[test]
fn an_import_and_export_keeps_what_the_row_cannot_hold() {
    let text = text_with_future_entry("booklet.pdf", b"bytes");
    let imported = import_native_design("f.psdd", text.as_bytes()).expect("imports");
    let files = &imported.detail.attached_files;
    assert_eq!(files.len(), 2, "the row still holds the file of its own");
    let whole = assembled_design_file(&files[0].content, files, None).expect("assembles");
    assert_future_entry(&whole, "booklet.pdf", b"bytes");

    let sheet = AttachmentBlob::new("sheet.txt", AttachmentRole::Pdf, b"sheet".to_vec());
    let text = text_with(std::slice::from_ref(&sheet));
    let imported = import_native_design("s.psdd", text.as_bytes()).expect("imports");
    let files = &imported.detail.attached_files;
    let whole = assembled_design_file(&files[0].content, files, None).expect("assembles");
    let (_, blobs) = design::parse_verified(&whole).expect("reads");
    assert_eq!(blobs, [sheet]);
}

/// Fails when a row file is skipped because its portable
/// name is taken, which drops its bytes and URL. Both orders give each payload the same name;
/// the second `.asc` is left out on purpose.
#[test]
fn row_files_whose_portable_names_coincide_are_both_exported() {
    let stored = text_with(&[]);
    let colon = row_file("a:b.pdf", "https://example.org/colon", b"colon");
    let plain = row_file("a_b.pdf", "https://example.org/plain", b"plain");
    for pair in [[&colon, &plain], [&plain, &colon]] {
        let mut files = vec![
            row_file("one.asc", "", b"one"),
            row_file("two.asc", "", b"two"),
            row_file("notes.txt", "", b"notes"),
        ];
        files.extend(pair.into_iter().cloned());

        let whole = assembled_design_file(stored.as_bytes(), &files, None).expect("assembles");
        let (_, blobs) = design::parse_verified(&whole).expect("reads");
        let held: Vec<(&str, &[u8], &str)> = blobs
            .iter()
            .map(|b| (b.name.as_str(), b.data.as_slice(), b.source_url.as_str()))
            .collect();
        let expected: [(&str, &[u8], &str); 4] = [
            ("a_b (2).pdf", b"colon", "https://example.org/colon"),
            ("a_b.pdf", b"plain", "https://example.org/plain"),
            ("notes.txt", b"notes", ""),
            ("one.asc", b"one", ""),
        ];
        assert_eq!(held, expected);
        let again = assembled_design_file(whole.as_bytes(), &files, None).expect("assembles");
        assert_eq!(again, whole, "a second export writes the same file");
    }
}

/// Fails when the diagram image drops an attached file that only shares its
/// name, or when the image's own copy among the files is carried twice.
#[test]
fn the_diagram_image_replaces_its_own_copy_only() {
    let files = [row_file("pic.png", "", &[1, 2, 3])];
    let same = row_attachment_blobs(&files, Some(("pic.png", &[1, 2, 3][..])));
    assert_eq!(same.len(), 1);
    assert_eq!(same[0].role, AttachmentRole::DiagramImage);

    let other = row_attachment_blobs(&files, Some(("pic.png", &[4, 5][..])));
    let held: Vec<(&str, &[u8])> = other
        .iter()
        .map(|b| (b.name.as_str(), b.data.as_slice()))
        .collect();
    let expected: [(&str, &[u8]); 2] = [("pic.png", &[1, 2, 3]), ("pic (2).png", &[4, 5])];
    assert_eq!(held, expected);
}
