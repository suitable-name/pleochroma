//! Tests for `FetchDesign`/`FetchAttachment`/`FetchDesignSource`/`FilterOptions`: the
//! single-record and metadata-lookup side of the library protocol, as opposed to
//! `tests::search`'s multi-row search/paging tests.

use super::fixtures::{fresh_library_path, populated_temp_db};
use crate::serve::library::handle_request;
use pleochroma_net::library::{
    FrostedTierWire, LibraryRequest, LibraryResponse, RangeFilterWire, SortOrderWire,
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, file::AttachedFile,
        frosting::StoredTierFrosting,
    },
};

#[test]
fn fetch_design_returns_metadata_only_never_attachment_content() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();

    let response = handle_request(&LibraryRequest::FetchDesign { entry_id: 1 }, &db);
    let LibraryResponse::Design(record) = response else {
        panic!("expected Design, got {response:?}");
    };
    assert_eq!(record.attachments.len(), 1);
    assert_eq!(record.attachments[0].name, "schedule.pdf");
    assert_eq!(record.attachments[0].size, 5);
    assert_eq!(record.angle_settings.len(), 1);
    assert_ne!(record.version, [0u8; 32]);

    drop(db);
    std::fs::remove_file(&path).ok();
}

/// `DesignRecord::preview_material` must carry the preset name a design's cached
/// previews were generated with, so a remote client can run the same stale-material
/// check the local path does. Asserts a genuinely stored value, not `None`, since
/// `None` would pin nothing.
#[test]
fn fetch_design_carries_the_stored_preview_material() {
    let path = populated_temp_db();
    let db = Database::new(Some(path.to_str().unwrap())).unwrap();

    // One candidate within tolerance -> chosen outright, no RNG draw, so this
    // fixture is deterministic.
    let candidates = [pleochroma_vault::model::material_match::RiPresetCandidate {
        name: "Diamond".to_string(),
        refractive_index: 2.417,
    }];
    let stored = db
        .ensure_preview_material_by(1, 2.417, &candidates, 0.01, &mut |_| 0)
        .unwrap();
    assert_eq!(stored.as_deref(), Some("Diamond"));

    let response = handle_request(&LibraryRequest::FetchDesign { entry_id: 1 }, &db);
    let LibraryResponse::Design(record) = response else {
        panic!("expected Design, got {response:?}");
    };
    assert_eq!(record.preview_material.as_deref(), Some("Diamond"));

    drop(db);
    std::fs::remove_file(&path).ok();
}

/// The ratio/symmetry/designer fields on `DesignRecord` must carry the same values
/// a local lookup sees. Builds its own fixture (rather than `populated_temp_db`,
/// which leaves them `None`) with every field set to a distinct, non-default value,
/// so this pins that each survives `to_record`/the wire, not merely that it exists.
#[test]
fn fetch_design_carries_the_stored_ratio_and_symmetry_fields() {
    let path = fresh_library_path("library-ratio");
    let path_str = path.to_str().unwrap();
    let db = Database::new(Some(path_str)).unwrap();

    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Round Brilliant".to_string(),
                url: "https://example.test/diagram/1".to_string(),
                design_id: "RB-1".to_string(),
            },
            "facetdiagrams.org",
        )
        .unwrap();
    let detail = FacetingDiagramDetail {
        page_url: "https://example.test/diagram/1".to_string(),
        shape: Some("Round".to_string()),
        refractive_index: Some("2.417".to_string()),
        hw_ratio: Some("1.0".to_string()),
        tw_ratio: Some("0.53".to_string()),
        uw_ratio: Some("0.16".to_string()),
        pw_ratio: Some("0.43".to_string()),
        cw_ratio: Some("0.14".to_string()),
        symmetry_order: Some("8".to_string()),
        mirror_symmetry: Some(true),
        designer: Some("Capps, Jerry".to_string()),
        ..Default::default()
    };
    db.save_diagram_detail(&detail, entry_id).unwrap();
    drop(db);

    let db = Database::open_read_only(path_str).unwrap();
    let response = handle_request(&LibraryRequest::FetchDesign { entry_id }, &db);
    let LibraryResponse::Design(record) = response else {
        panic!("expected Design, got {response:?}");
    };
    assert_eq!(record.hw_ratio.as_deref(), Some("1.0"));
    assert_eq!(record.tw_ratio.as_deref(), Some("0.53"));
    assert_eq!(record.uw_ratio.as_deref(), Some("0.16"));
    assert_eq!(record.pw_ratio.as_deref(), Some("0.43"));
    assert_eq!(record.cw_ratio.as_deref(), Some("0.14"));
    assert_eq!(record.symmetry_order.as_deref(), Some("8"));
    assert_eq!(record.mirror_symmetry, Some(true));
    assert_eq!(record.designer.as_deref(), Some("Capps, Jerry"));
    assert_ne!(record.version, [0u8; 32]);

    drop(db);
    std::fs::remove_file(&path).ok();
}

/// `source_citation`/`pdf_file`/`gem_file`/`shape_category` must reach a remote client the
/// same way the ratio/symmetry fields above do. Pins that `Database::get_diagram_full_meta`
/// selects these four columns and that `convert::to_record` maps them through.
#[test]
fn fetch_design_carries_the_stored_citation_and_shape_category_fields() {
    let path = fresh_library_path("library-citation");
    let path_str = path.to_str().unwrap();
    let db = Database::new(Some(path_str)).unwrap();

    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Competition Entry".to_string(),
                url: "https://example.test/diagramus/1".to_string(),
                design_id: String::new(),
            },
            "facetdiagrams.org",
        )
        .unwrap();
    let detail = FacetingDiagramDetail {
        page_url: "https://example.test/diagramus/1".to_string(),
        source_citation: Some("Lapidary Journal, May 1994, p95".to_string()),
        pdf_file: Some("2002SSCMasters.pdf".to_string()),
        gem_file: Some("USFG-SSC-2020-Novice-1.gem".to_string()),
        shape_category: Some("5".to_string()),
        ..Default::default()
    };
    db.save_diagram_detail(&detail, entry_id).unwrap();
    drop(db);

    let db = Database::open_read_only(path_str).unwrap();
    let response = handle_request(&LibraryRequest::FetchDesign { entry_id }, &db);
    let LibraryResponse::Design(record) = response else {
        panic!("expected Design, got {response:?}");
    };
    assert_eq!(
        record.source_citation.as_deref(),
        Some("Lapidary Journal, May 1994, p95")
    );
    assert_eq!(record.pdf_file.as_deref(), Some("2002SSCMasters.pdf"));
    assert_eq!(
        record.gem_file.as_deref(),
        Some("USFG-SSC-2020-Novice-1.gem")
    );
    assert_eq!(record.shape_category.as_deref(), Some("5"));

    drop(db);
    std::fs::remove_file(&path).ok();
}

#[test]
fn fetch_design_for_an_unknown_id_is_not_found() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();

    let response = handle_request(&LibraryRequest::FetchDesign { entry_id: 999 }, &db);
    assert_eq!(response, LibraryResponse::NotFound);

    drop(db);
    std::fs::remove_file(&path).ok();
}

#[test]
fn fetch_attachment_returns_exactly_that_attachments_bytes() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();

    let response = handle_request(&LibraryRequest::FetchAttachment { attachment_id: 1 }, &db);
    assert_eq!(
        response,
        LibraryResponse::Attachment {
            name: "schedule.pdf".to_string(),
            content: vec![1, 2, 3, 4, 5],
        }
    );

    drop(db);
    std::fs::remove_file(&path).ok();
}

#[test]
fn fetch_attachment_for_an_unknown_id_is_not_found() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();

    let response = handle_request(&LibraryRequest::FetchAttachment { attachment_id: 999 }, &db);
    assert_eq!(response, LibraryResponse::NotFound);

    drop(db);
    std::fs::remove_file(&path).ok();
}

/// `FilterOptions` serves `Database::get_unique_shapes`, the union of the seeded
/// canonical vocabulary and the shapes actually present in the library -- a remote
/// client gets the full picker list, exactly as a local one does.
#[test]
fn filter_options_reports_the_seeded_shape_alongside_the_canonical_vocabulary() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();

    let response = handle_request(&LibraryRequest::FilterOptions, &db);
    let LibraryResponse::FilterOptions { shapes, .. } = response else {
        panic!("expected FilterOptions, got {response:?}");
    };

    assert!(
        shapes.iter().any(|i: &String| i == "Round"),
        "the served library's own shape must still be reported, got {shapes:?}"
    );
    assert!(
        shapes.iter().any(|i: &String| i == "Marquise"),
        "the seeded canonical vocabulary must reach a remote client too, got {shapes:?}"
    );
    // "Round" is both seeded and present on the fixture -- must dedupe.
    assert_eq!(
        shapes.iter().filter(|s| *s == "Round").count(),
        1,
        "a shape in both the vocabulary and the data must appear once, got {shapes:?}"
    );

    drop(db);
    std::fs::remove_file(&path).ok();
}

/// [`LibraryRequest::FetchDesignSource`] returns the exact text of a design's attached `.asc`
/// file. The entry is built here, since `populated_temp_db` attaches only `schedule.pdf`.
#[test]
fn fetch_design_source_returns_the_attached_asc_files_exact_text() {
    let path = fresh_library_path("library-source");
    let path_str = path.to_str().unwrap();
    let db = Database::new(Some(path_str)).unwrap();

    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Round Brilliant".to_string(),
                url: "https://example.test/diagram/1".to_string(),
                design_id: "RB-1".to_string(),
            },
            "facetdiagrams.org",
        )
        .unwrap();
    let asc_text = "GemCad 5.0\nR1  c 41.0 96\n";
    let detail = FacetingDiagramDetail {
        page_url: "https://example.test/diagram/1".to_string(),
        shape: Some("Round".to_string()),
        attached_files: vec![AttachedFile {
            name: "round-brilliant.asc".to_string(),
            url: "https://example.test/round-brilliant.asc".to_string(),
            content: asc_text.as_bytes().to_vec(),
        }],
        ..Default::default()
    };
    db.save_diagram_detail(&detail, entry_id).unwrap();
    drop(db);

    let ro = Database::open_read_only(path_str).unwrap();
    let response = handle_request(&LibraryRequest::FetchDesignSource { entry_id }, &ro);
    assert_eq!(
        response,
        LibraryResponse::DesignSource {
            entry_id,
            file_name: "round-brilliant.asc".to_string(),
            asc_text: asc_text.to_string(),
            frosting: Vec::new(),
        }
    );

    drop(ro);
    std::fs::remove_file(&path).ok();
}

/// Saves a library entry called `title` whose only attachment is `{title}.asc`, and returns its
/// id.
fn save_asc_entry(db: &Database, title: &str) -> i64 {
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_string(),
                url: format!("https://example.test/diagram/{title}"),
                design_id: String::new(),
            },
            "facetdiagrams.org",
        )
        .unwrap();
    let detail = FacetingDiagramDetail {
        page_url: format!("https://example.test/diagram/{title}"),
        attached_files: vec![AttachedFile {
            name: format!("{title}.asc"),
            url: String::new(),
            content: b"GemCad 5.0\nR1  c 41.0 96\n".to_vec(),
        }],
        ..Default::default()
    };
    db.save_diagram_detail(&detail, entry_id).unwrap();
    entry_id
}

/// The stored frosting of `entry_id` as `FetchDesign` carries it in the record and as
/// `FetchDesignSource` carries it beside the `.asc` text, in that order.
fn fetched_frosting(db: &Database, entry_id: i64) -> (Vec<FrostedTierWire>, Vec<FrostedTierWire>) {
    let response = handle_request(&LibraryRequest::FetchDesign { entry_id }, db);
    let LibraryResponse::Design(record) = response else {
        panic!("expected Design, got {response:?}");
    };
    let response = handle_request(&LibraryRequest::FetchDesignSource { entry_id }, db);
    let LibraryResponse::DesignSource { frosting, .. } = response else {
        panic!("expected DesignSource, got {response:?}");
    };
    (record.frosting, frosting)
}

/// A library design with a stored frosting: `FetchDesign` carries it in the record and
/// `FetchDesignSource` beside the `.asc` text, both read through a read-only connection (how
/// the worker serves); a design without any reads as unfrosted on both.
#[test]
fn the_stored_frosting_reaches_a_remote_client_through_both_fetches() {
    let path = fresh_library_path("library-frosting");
    let path_str = path.to_str().unwrap();
    let db = Database::new(Some(path_str)).unwrap();
    let frosted_id = save_asc_entry(&db, "Frosted");
    let polished_id = save_asc_entry(&db, "Polished");
    db.set_diagram_frosting(
        frosted_id,
        &[
            StoredTierFrosting::whole(0),
            StoredTierFrosting {
                tier: 2,
                facets: vec![1, 3],
            },
        ],
    )
    .unwrap();
    drop(db);

    let expected = vec![
        FrostedTierWire {
            tier: 0,
            facets: Vec::new(),
        },
        FrostedTierWire {
            tier: 2,
            facets: vec![1, 3],
        },
    ];
    let ro = Database::open_read_only(path_str).unwrap();

    let (in_record, beside_source) = fetched_frosting(&ro, frosted_id);
    assert_eq!(in_record, expected);
    assert_eq!(beside_source, expected);

    let (in_record, beside_source) = fetched_frosting(&ro, polished_id);
    assert_eq!(in_record, []);
    assert_eq!(beside_source, []);

    drop(ro);
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(path.with_extension("sqlite-wal")).ok();
    std::fs::remove_file(path.with_extension("sqlite-shm")).ok();
}

/// A concave design's stored tier and facet counts reach a remote client in the record, and
/// a planar design reads `(0, 0)`. The mirror stores these counts instead of guessing them from
/// the index text.
#[test]
fn a_concave_designs_stored_counts_reach_a_remote_client_in_the_record() {
    let db = Database::new(Some(":memory:")).unwrap();
    let save = |title: &str, tiers: u32, facets: u32| {
        let entry_id = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: title.to_string(),
                    url: format!("https://example.test/diagram/{title}"),
                    design_id: String::new(),
                },
                "facetdiagrams.org",
            )
            .unwrap();
        db.save_diagram_detail(
            &FacetingDiagramDetail {
                concave_tiers: tiers,
                concave_facets: facets,
                ..Default::default()
            },
            entry_id,
        )
        .unwrap();
        entry_id
    };
    let scooped = save("Scooped", 2, 12);
    let planar = save("Planar", 0, 0);
    let counts = |entry_id: i64| {
        let response = handle_request(&LibraryRequest::FetchDesign { entry_id }, &db);
        let LibraryResponse::Design(record) = response else {
            panic!("expected Design, got {response:?}");
        };
        (record.concave_tiers, record.concave_facets)
    };
    assert_eq!(counts(scooped), (2, 12));
    assert_eq!(counts(planar), (0, 0));
}

/// A design saved together with its frosting is fetched with both and one revision token:
/// the token of the fetched record is the `design_version` its search row carries, and
/// it moves with the next save, so a client that keys on it sees the replace. The fetch reads the
/// stamp, the record and the frosting in one snapshot (`Database::read_design_snapshot`, whose
/// race is pinned in the vault).
#[test]
fn a_design_saved_with_its_frosting_is_fetched_with_both_under_one_token() {
    let db = Database::new(Some(":memory:")).unwrap();
    let entry = |title: &str| FacetingDiagramEntry {
        title: title.to_string(),
        url: "https://example.test/diagram/frosted".to_string(),
        design_id: String::new(),
    };
    let detail = FacetingDiagramDetail {
        page_url: "https://example.test/diagram/frosted".to_string(),
        ..Default::default()
    };
    let entry_id = db
        .save_design_with_frosting(
            &entry("Frosted"),
            &detail,
            &[StoredTierFrosting::whole(2)],
            "facetdiagrams.org",
            None,
        )
        .unwrap();

    let fetch = |db: &Database| {
        let LibraryResponse::Design(record) =
            handle_request(&LibraryRequest::FetchDesign { entry_id }, db)
        else {
            panic!("expected Design");
        };
        *record
    };
    let first = fetch(&db);
    assert_eq!(
        first.frosting,
        [FrostedTierWire {
            tier: 2,
            facets: Vec::new()
        }]
    );
    assert_ne!(first.version, [0u8; 32], "the stamp read");
    let LibraryResponse::SearchResults { items, .. } = handle_request(
        &LibraryRequest::Search {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            order: SortOrderWire::default(),
            tag_filter: None,
        },
        &db,
    ) else {
        panic!("expected SearchResults");
    };
    assert_eq!(items[0].design_version, first.version);

    // The next replace, with another frosting, moves the token together with the frosting.
    db.save_design_with_frosting(&entry("Frosted"), &detail, &[], "facetdiagrams.org", None)
        .unwrap();
    let second = fetch(&db);
    assert_ne!(second.version, first.version);
    assert_eq!(second.frosting, Vec::new());
}

/// A file over the reply limit is refused from its stored size, before the BLOB is
/// loaded, with an error naming that size; a file at the limit is served. The default limit is
/// 64 MiB, below the transport's frame cap, so the peer gets a reply instead of a closed
/// connection.
#[test]
fn a_file_over_the_reply_limit_is_refused_with_an_error_naming_its_size() {
    use crate::serve::library::handlers::{
        LIBRARY_ERROR_CODE, MAX_FILE_REPLY_BYTES, load_attachment_within,
    };

    let db = Database::new(Some(":memory:")).unwrap();
    let entry_id = save_asc_entry(&db, "Big");
    let LibraryResponse::Design(record) =
        handle_request(&LibraryRequest::FetchDesign { entry_id }, &db)
    else {
        panic!("expected Design");
    };
    let attachment = &record.attachments[0];
    let size = attachment.size;

    let error = load_attachment_within(&db, attachment.id, size - 1).unwrap_err();
    assert_eq!(error.code, LIBRARY_ERROR_CODE);
    assert!(
        error.message.contains(&size.to_string()),
        "{}",
        error.message
    );

    let (name, content) = load_attachment_within(&db, attachment.id, size)
        .unwrap()
        .expect("a file at the limit is served");
    assert_eq!(name, "Big.asc");
    assert_eq!(u64::try_from(content.len()).unwrap(), size);

    assert!(
        load_attachment_within(&db, attachment.id + 1_000, 0)
            .unwrap()
            .is_none(),
        "an unknown id is not a refusal"
    );
    assert!(MAX_FILE_REPLY_BYTES < u64::from(pleochroma_net::framing::MAX_FRAME_LEN));

    // Through the request path, under the real limit, the file is served as before.
    let response = handle_request(
        &LibraryRequest::FetchAttachment {
            attachment_id: attachment.id,
        },
        &db,
    );
    assert!(matches!(response, LibraryResponse::Attachment { .. }));
}

/// A `FetchDesign` token taken before a frosting or preview-material write is stale after it:
/// both are part of the record, so a client that keys on the token refetches, and a
/// search row's `design_version` moves with it. A write that changes nothing keeps the token.
#[test]
fn a_token_taken_before_a_frosting_or_material_write_is_stale_after_it() {
    let db = Database::new(Some(":memory:")).unwrap();
    let entry_id = save_asc_entry(&db, "Moving");
    let token = |db: &Database| {
        let LibraryResponse::Design(record) =
            handle_request(&LibraryRequest::FetchDesign { entry_id }, db)
        else {
            panic!("expected Design");
        };
        *record
    };

    let before = token(&db);
    db.set_diagram_frosting(entry_id, &[StoredTierFrosting::whole(1)])
        .unwrap();
    let after_frosting = token(&db);
    assert_ne!(after_frosting.version, before.version, "frosting moved it");
    assert_eq!(after_frosting.frosting.len(), 1);

    db.set_diagram_frosting(entry_id, &[StoredTierFrosting::whole(1)])
        .unwrap();
    assert_eq!(
        token(&db).version,
        after_frosting.version,
        "the same frosting again keeps the token"
    );

    db.set_preview_material(
        entry_id,
        "Ruby",
        None,
        pleochroma_vault::model::preview::PreviewMaterialSource::DesignFile,
    )
    .unwrap();
    let after_material = token(&db);
    assert_ne!(after_material.version, after_frosting.version, "material");

    db.set_preview_material(
        entry_id,
        "Sapphire",
        None,
        pleochroma_vault::model::preview::PreviewMaterialSource::RefractiveIndex,
    )
    .unwrap();
    assert_ne!(
        token(&db).version,
        after_material.version,
        "another material"
    );
}

/// A design with SOME attachment but no `.asc` among them (the `populated_temp_db`
/// fixture: only `schedule.pdf`) has no genuine source text to send --
/// `DesignSourceNotAvailable`, not `NotFound` (the entry itself is real).
#[test]
fn fetch_design_source_for_a_design_with_no_asc_attachment_is_not_available() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();

    let response = handle_request(&LibraryRequest::FetchDesignSource { entry_id: 1 }, &db);
    assert_eq!(response, LibraryResponse::DesignSourceNotAvailable);

    drop(db);
    std::fs::remove_file(&path).ok();
}

/// An `entry_id` with no matching row at all is `NotFound`, distinct from
/// `DesignSourceNotAvailable` (which means the entry exists but lacks a `.asc`).
#[test]
fn fetch_design_source_for_an_unknown_entry_is_not_found() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();

    let response = handle_request(&LibraryRequest::FetchDesignSource { entry_id: 999 }, &db);
    assert_eq!(response, LibraryResponse::NotFound);

    drop(db);
    std::fs::remove_file(&path).ok();
}

/// `FetchDesignNative` returns the `.psdd` attachment's bytes untouched (a binary
/// payload with a NUL and a non-UTF-8 byte, so any text round trip would corrupt it),
/// and a design without one is `DesignNativeNotAvailable`, an unknown id `NotFound`.
#[test]
fn fetch_design_native_returns_the_attachment_bytes_verbatim() {
    let path = fresh_library_path("library-native");
    let path_str = path.to_str().unwrap();
    let db = Database::new(Some(path_str)).unwrap();

    let mut ids = Vec::new();
    for (n, files) in [
        (
            1,
            vec![
                ("schedule.pdf", b"%PDF".to_vec()),
                ("scooped.psdd", vec![b'v', 0, 0xFF, b'\n']),
            ],
        ),
        (2, vec![("schedule.pdf", b"%PDF".to_vec())]),
    ] {
        let entry_id = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: format!("Design {n}"),
                    url: format!("https://example.test/diagram/{n}"),
                    design_id: format!("D-{n}"),
                },
                "facetdiagrams.org",
            )
            .unwrap();
        let detail = FacetingDiagramDetail {
            page_url: format!("https://example.test/diagram/{n}"),
            attached_files: files
                .into_iter()
                .map(|(name, content)| AttachedFile {
                    name: name.to_string(),
                    url: format!("https://example.test/{name}"),
                    content,
                })
                .collect(),
            ..Default::default()
        };
        db.save_diagram_detail(&detail, entry_id).unwrap();
        ids.push(entry_id);
    }
    drop(db);

    let ro = Database::open_read_only(path_str).unwrap();
    assert_eq!(
        handle_request(&LibraryRequest::FetchDesignNative { entry_id: ids[0] }, &ro),
        LibraryResponse::DesignNative {
            entry_id: ids[0],
            file_name: "scooped.psdd".to_string(),
            content: vec![b'v', 0, 0xFF, b'\n'],
        }
    );
    assert_eq!(
        handle_request(&LibraryRequest::FetchDesignNative { entry_id: ids[1] }, &ro),
        LibraryResponse::DesignNativeNotAvailable
    );
    assert_eq!(
        handle_request(&LibraryRequest::FetchDesignNative { entry_id: 9999 }, &ro),
        LibraryResponse::NotFound
    );

    drop(ro);
    std::fs::remove_file(&path).ok();
}
