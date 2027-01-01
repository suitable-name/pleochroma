//! What `FetchDesignSource` makes of each kind of design file, and the shape of the library's
//! error replies: a `.asc` decoded as Windows-1252, a `.gcs` converted (with its frosting), a
//! `.gem`/`.gcs` that does not read, a conversion that panics, and a database failure that
//! never shows its cause to the peer.

use super::fixtures::fresh_library_path;
use crate::serve::library::{LIBRARY_ERROR_CODE, handle_request, handlers};
use pleochroma_net::library::{LibraryRequest, LibraryResponse};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, file::AttachedFile,
        frosting::StoredTierFrosting,
    },
};

/// A square step cut after the Gem Cut Studio manual's example: four tiers, a gear of 96. The
/// pavilion tier's `frosting` attribute is `frosting` (`"0"` polished, `"1"` frosted).
fn gcs_text(frosting: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="windows-1252"?>
<GemCutStudio version="1000">
  <index gear="96" base="0" symmetry="4" mirror="0"/>
  <tier angle="137.00000000000003" depth="0.67470026016235329" name="P1" instructions="Cut to point" visible="true" guide="false" frosting="{frosting}">
    <facet nx="-0" ny="-0.68199836006249825" nz="-0.73135370161917068" index_angle="0"/>
    <facet nx="-0.68199836006249825" ny="-4.1760355433714127e-017" nz="-0.73135370161917068" index_angle="90"/>
    <facet nx="-8.3520710867428254e-017" ny="0.68199836006249825" nz="-0.73135370161917068" index_angle="180"/>
    <facet nx="0.68199836006249825" ny="1.2528106630114239e-016" nz="-0.73135370161917068" index_angle="270"/>
  </tier>
  <tier angle="90" depth="1" name="G1" instructions="Level girdle" visible="true" guide="false" frosting="0">
    <facet nx="0" ny="1" nz="0" index_angle="0"/>
    <facet nx="1" ny="6.123233995736766e-017" nz="0" index_angle="90"/>
    <facet nx="1.2246467991473532e-016" ny="-1" nz="0" index_angle="180"/>
    <facet nx="-1" ny="-1.8369701987210297e-016" nz="0" index_angle="270"/>
  </tier>
  <tier angle="32" depth="0.57782161235809326" name="C1" instructions="Set girdle width" visible="true" guide="false" frosting="0">
    <facet nx="-0" ny="-0.5299192642332049" nz="0.84804809615642596" index_angle="0"/>
    <facet nx="0.5299192642332049" ny="-3.2448196537485745e-017" nz="0.84804809615642596" index_angle="90"/>
    <facet nx="6.489639307497149e-017" ny="0.5299192642332049" nz="0.84804809615642596" index_angle="180"/>
    <facet nx="-0.5299192642332049" ny="9.7344589612457222e-017" nz="0.84804809615642596" index_angle="270"/>
  </tier>
  <tier angle="7.0167092985348768e-015" depth="0.46025484800338745" name="T" instructions="" visible="true" guide="false" frosting="0">
    <facet nx="-0" ny="-1.2246467991473532e-016" nz="1" index_angle="0"/>
  </tier>
  <render refractive_index="1.54" dispersion="0" clarity="100" density="1" lighting_model="Random">
    <color r="1" g="1" b="1"/>
  </render>
</GemCutStudio>
"#
    )
}

/// Serves `FetchDesignSource` for a fresh library whose one design carries the single attachment
/// `file_name` with `content`.
fn source_of(label: &str, file_name: &str, content: Vec<u8>) -> LibraryResponse {
    let path = fresh_library_path(label);
    let path_str = path.to_str().unwrap();
    let db = Database::new(Some(path_str)).unwrap();
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Source".to_string(),
                url: "https://example.test/diagram/source".to_string(),
                design_id: String::new(),
            },
            "facetdiagrams.org",
        )
        .unwrap();
    let detail = FacetingDiagramDetail {
        page_url: "https://example.test/diagram/source".to_string(),
        attached_files: vec![AttachedFile {
            name: file_name.to_string(),
            url: String::new(),
            content,
        }],
        ..Default::default()
    };
    db.save_diagram_detail(&detail, entry_id).unwrap();
    drop(db);

    let ro = Database::open_read_only(path_str).unwrap();
    let response = handle_request(&LibraryRequest::FetchDesignSource { entry_id }, &ro);
    drop(ro);
    std::fs::remove_file(&path).ok();
    response
}

fn error_message(response: LibraryResponse) -> String {
    let LibraryResponse::Error(error) = response else {
        panic!("expected an Error, got {response:?}");
    };
    assert_eq!(error.code, LIBRARY_ERROR_CODE);
    assert_eq!(error.request_id, None);
    error.message
}

/// A legacy `.asc` carries its degree sign as the Windows-1252 byte 0xB0; it reaches the viewer
/// as `°`, not as U+FFFD, through the worker's reply.
#[test]
fn a_windows_1252_asc_reaches_the_client_with_its_degree_sign() {
    let response = source_of(
        "source-1252",
        "legacy.asc",
        b"GemCad 5.0\nAngle 41\xB0\n".to_vec(),
    );

    let LibraryResponse::DesignSource {
        file_name,
        asc_text,
        ..
    } = response
    else {
        panic!("expected DesignSource, got {response:?}");
    };
    assert_eq!(file_name, "legacy.asc");
    assert!(asc_text.contains("41\u{b0}"), "{asc_text:?}");
    assert!(!asc_text.contains('\u{fffd}'), "{asc_text:?}");
}

/// A `.gcs` is converted to `.asc` cutting instructions under `<stem>.asc`, and its frosting
/// rides beside the text (`.asc` has no notation for it): a frosted tier gives a non-empty list,
/// a polished design an empty one.
#[test]
fn a_gcs_is_converted_to_asc_and_carries_its_frosting() {
    let polished = source_of(
        "source-gcs-polished",
        "step.gcs",
        gcs_text("0").into_bytes(),
    );
    let LibraryResponse::DesignSource {
        file_name,
        asc_text,
        frosting,
        ..
    } = polished
    else {
        panic!("expected DesignSource, got {polished:?}");
    };
    assert_eq!(
        file_name, "step.asc",
        "the converted file is offered as .asc"
    );
    assert_ne!(asc_text, "");
    assert_eq!(frosting, Vec::new(), "a polished design has no frosting");

    let frosted = source_of("source-gcs-frosted", "step.gcs", gcs_text("1").into_bytes());
    let LibraryResponse::DesignSource { frosting, .. } = frosted else {
        panic!("expected DesignSource, got {frosted:?}");
    };
    assert!(!frosting.is_empty(), "the frosted tier is lost");
}

/// A `.gem` that is not one is an error reply carrying the reader's message, not a dead
/// connection and not an empty source.
#[test]
fn a_gem_that_does_not_read_is_an_error_naming_the_file() {
    let response = source_of("source-bad-gem", "broken.gem", b"not a gem".to_vec());

    let message = error_message(response);
    assert!(
        message.starts_with("'broken.gem' could not be read: not a readable .gem file"),
        "{message}"
    );
}

#[test]
fn a_gcs_that_does_not_read_is_an_error_naming_the_file() {
    let response = source_of("source-bad-gcs", "broken.gcs", b"<not-gcs/>".to_vec());

    let message = error_message(response);
    assert!(
        message.starts_with("'broken.gcs' could not be read:"),
        "{message}"
    );
}

/// A conversion that panics is caught: the reply is an error that names the file and says
/// "internal error", never the panic message, and the thread lives on to answer the next request.
#[test]
fn a_conversion_that_panics_is_an_error_reply_not_a_dead_thread() {
    let response = handlers::converted_source_reply(7, "odd.gem", &[], || {
        panic!("scripted failure of the conversion")
    });

    let message = error_message(response);
    assert_eq!(message, "'odd.gem' could not be read: internal error");
}

/// A conversion that succeeds answers with its own frosting only when the design has no stored
/// one; a stored frosting wins.
#[test]
fn the_stored_frosting_wins_over_the_files_own() {
    let converted = || {
        pleochroma_vault::local::design_file_to_asc_text(
            "step.gcs",
            pleochroma_vault::local::DesignFileKind::Gcs,
            gcs_text("1").as_bytes(),
        )
    };
    let from_file = handlers::converted_source_reply(1, "step.gcs", &[], converted);
    let LibraryResponse::DesignSource {
        frosting: from_file,
        ..
    } = from_file
    else {
        panic!("expected DesignSource");
    };
    assert!(!from_file.is_empty(), "the file's own frosting");

    // A tier the file does not frost, so the two lists differ.
    let stored = [StoredTierFrosting::whole(3)];
    let with_stored = handlers::converted_source_reply(1, "step.gcs", &stored, converted);
    let LibraryResponse::DesignSource {
        frosting: with_stored,
        ..
    } = with_stored
    else {
        panic!("expected DesignSource");
    };
    assert_eq!(
        with_stored.len(),
        1,
        "the stored frosting replaces the file's"
    );
    assert_ne!(with_stored, from_file, "the file's own frosting was served");
}

/// A database failure is logged server-side and reported to the peer as a generic error: its
/// cause (a path, a SQL message) never reaches the wire.
#[test]
fn a_database_error_reaches_the_peer_without_its_cause() {
    let cause = anyhow::anyhow!("no such table: secret_table at C:/private/library.sqlite");

    let message = error_message(handlers::db_error("scripted_operation", &cause));

    assert_eq!(message, "internal error serving the design library");
    assert!(!message.contains("secret_table"));
    assert!(!message.contains("private"));
}

/// A library file holding one design with the single attachment `file_name`; returns the file
/// (removed with its folder on drop) and the entry id.
fn library_with(
    label: &str,
    file_name: &str,
    content: Vec<u8>,
) -> (super::fixtures::TempLibrary, i64) {
    let path = fresh_library_path(label);
    let db = Database::new(Some(path.to_str().unwrap())).unwrap();
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Held".to_string(),
                url: "https://example.test/diagram/held".to_string(),
                design_id: String::new(),
            },
            "facetdiagrams.org",
        )
        .unwrap();
    let detail = FacetingDiagramDetail {
        page_url: "https://example.test/diagram/held".to_string(),
        attached_files: vec![AttachedFile {
            name: file_name.to_string(),
            url: String::new(),
            content,
        }],
        ..Default::default()
    };
    db.save_diagram_detail(&detail, entry_id).unwrap();
    drop(db);
    (path, entry_id)
}

/// The design-source and native-design handlers refuse a file over the limit from its
/// stored size, with an error naming that size, and serve it at the limit.
#[test]
fn a_design_file_over_the_limit_is_refused_by_both_file_handlers_naming_its_size() {
    let content = b"GemCad 5.0\nAngle 41\n".to_vec();
    let size = u64::try_from(content.len()).unwrap();
    for (label, name, native) in [
        ("limit-source", "big.asc", false),
        ("limit-native", "big.psdd", true),
    ] {
        let (path, entry_id) = library_with(label, name, content.clone());
        let db = Database::open_read_only(path.to_str().unwrap()).unwrap();
        let over = |limit| {
            if native {
                handlers::design_native_within(&db, entry_id, limit)
            } else {
                handlers::design_source_within(&db, entry_id, limit)
            }
        };
        let message = error_message(over(size - 1));
        assert!(message.contains(&size.to_string()), "{label}: {message}");
        assert!(
            !matches!(over(size), LibraryResponse::Error(_)),
            "{label}: a file at the limit is served"
        );
    }
}

/// Counts the largest single write; reads nothing.
struct CountingWriter {
    largest: usize,
    total: usize,
}

impl std::io::Read for CountingWriter {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Ok(0)
    }
}

impl crate::blocks::deadline_stream::TimeoutRead for CountingWriter {
    fn set_read_timeout(&mut self, _: Option<std::time::Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl crate::blocks::deadline_stream::TimeoutWrite for CountingWriter {
    fn set_write_timeout(&mut self, _duration: Option<std::time::Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl std::io::Write for CountingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.largest = self.largest.max(buf.len());
        self.total += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A large attachment is encoded straight into the socket in bounded writes, never as
/// one buffer beside the file. Fails when the reply is encoded whole before it is written.
#[test]
fn a_large_attachment_reaches_the_socket_in_bounded_writes() {
    const CHUNK: usize = pleochroma_net::messages::STREAM_CHUNK;
    let size = 10 * CHUNK;
    let (path, entry_id) = library_with("large-attachment", "large.pdf", vec![7_u8; size]);
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();
    let LibraryResponse::Design(record) =
        handle_request(&LibraryRequest::FetchDesign { entry_id }, &db)
    else {
        panic!("expected Design");
    };
    drop(db);
    let handle = crate::serve::library::LibraryHandle::lazy(path.to_path_buf(), None);
    let message = pleochroma_net::messages::ClientMessage::Library(Box::new(
        LibraryRequest::FetchAttachment {
            attachment_id: record.attachments[0].id,
        },
    ));
    let mut wire = CountingWriter {
        largest: 0,
        total: 0,
    };

    let timeouts = crate::serve::ConnectionTimeouts::default();
    crate::serve::connection::handle_non_render_message(
        &mut wire,
        &message,
        Some(&handle),
        &timeouts.replies(timeouts.standing_write),
    )
    .unwrap();

    assert!(
        wire.total > size,
        "the whole file was written: {}",
        wire.total
    );
    assert!(wire.largest <= CHUNK, "one write of {} bytes", wire.largest);
}

/// A design file of the design library (`pleochroma_vault::test_designs`; skipped
/// without the library) is converted to `.asc` by the worker. The library holds `.asc` and
/// `.gcs` files and the vault has no `.gem` writer, so the real file read is the `.gcs`.
#[test]
fn a_design_file_from_the_library_is_converted_to_asc_by_the_worker() {
    use pleochroma_vault::test_designs::{self, TestDesign};
    let design = TestDesign::OctabarXGcs;
    let Some(text) = test_designs::asc(design) else {
        return;
    };
    let response = source_of("source-library-gcs", design.file_name(), text.into_bytes());
    let LibraryResponse::DesignSource {
        file_name,
        asc_text,
        ..
    } = response
    else {
        panic!("expected DesignSource, got {response:?}");
    };
    assert!(
        std::path::Path::new(&file_name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("asc")),
        "{file_name}"
    );
    assert_ne!(asc_text, "");
}

/// A `.asc` text over `MAX_ASC_TEXT_BYTES` (the file itself is far under the attachment
/// cap, so the file check passes) is answered with the generic error instead of a reply every
/// client would refuse; a text at the limit is served.
#[test]
fn a_design_source_over_the_text_limit_is_answered_with_the_generic_error() {
    let over = source_of(
        "source-over-text",
        "big.asc",
        vec![b'a'; pleochroma_net::library::MAX_ASC_TEXT_BYTES + 1],
    );
    let message = error_message(over);
    assert!(
        !message.contains("asc_text"),
        "the cause stays on the server: {message}"
    );

    let at = source_of(
        "source-at-text",
        "big.asc",
        vec![b'a'; pleochroma_net::library::MAX_ASC_TEXT_BYTES],
    );
    assert!(
        matches!(&at, LibraryResponse::DesignSource { asc_text, .. } if asc_text.len() == pleochroma_net::library::MAX_ASC_TEXT_BYTES),
        "a text at the limit is served"
    );
}

/// The limits of `pleochroma-net` equal the values of the crates they mirror (the net crate
/// depends on neither), and the worker's own file cap equals the net content cap.
#[test]
fn the_library_reply_limits_equal_the_limits_of_the_crates_they_mirror() {
    use pleochroma_formats::native::design::{MAX_ATTACHMENT_BYTES, MAX_ATTACHMENT_NAME_BYTES};
    use pleochroma_net::library::{
        MAX_ATTACHMENT_CONTENT_BYTES, MAX_ATTACHMENT_NAME_BYTES as NET_NAME_BYTES, MAX_SEARCH_ROWS,
    };
    assert_eq!(
        u64::try_from(MAX_ATTACHMENT_CONTENT_BYTES).unwrap(),
        MAX_ATTACHMENT_BYTES
    );
    assert_eq!(
        u64::try_from(MAX_ATTACHMENT_CONTENT_BYTES).unwrap(),
        handlers::MAX_FILE_REPLY_BYTES
    );
    assert_eq!(NET_NAME_BYTES, MAX_ATTACHMENT_NAME_BYTES);
    assert_eq!(
        i64::try_from(MAX_SEARCH_ROWS).unwrap(),
        pleochroma_vault::db::sqlite::SEARCH_RESULT_CAP
    );
    assert_eq!(
        MAX_SEARCH_ROWS,
        pleochroma_vault::local::search::SEARCH_RESULT_CAP
    );
}
