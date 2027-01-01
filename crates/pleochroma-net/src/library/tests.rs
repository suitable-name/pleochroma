//! Round-trip and wire-stability tests for the library-sync protocol: filter/record
//! types, [`super::LibraryRequest`], and [`super::LibraryResponse`].

use super::*;
use crate::messages::{read_message, write_message};

/// Writes `value` as a message and reads it back.
fn round_trip<T>(value: &T) -> T
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    let mut buf = Vec::new();
    write_message(&mut buf, value).unwrap();
    read_message(&mut std::io::Cursor::new(buf)).unwrap()
}

fn sample_summary() -> DesignSummary {
    DesignSummary {
        entry_id: 42,
        title: "Round Brilliant".to_string(),
        url: "https://example.test/diagram/42".to_string(),
        design_id: Some("RB-1".to_string()),
        shape: Some("Round".to_string()),
        index_gear: Some("96".to_string()),
        facets_count: Some("57".to_string()),
        designer_info: Some("Capps, Jerry".to_string()),
        lw_ratio: Some("1.00".to_string()),
        refractive_index: Some("2.417".to_string()),
        volume: Some("0.65".to_string()),
        competition_diagram: Some("SSC 2002".to_string()),
        ignored: false,
        version: [7u8; 32],
        design_version: [8u8; 32],
        concave_tiers: 2,
    }
}

#[test]
fn library_request_variants_round_trip() {
    for req in [
        LibraryRequest::Search {
            query: "round".to_string(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            order: SortOrderWire::default(),
            tag_filter: None,
        },
        LibraryRequest::Search {
            query: "round".to_string(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            order: SortOrderWire::Title,
            tag_filter: Some("Favorites".to_string()),
        },
        LibraryRequest::FilterOptions,
        LibraryRequest::FetchDesign { entry_id: 42 },
        LibraryRequest::FetchAttachment { attachment_id: 9 },
        LibraryRequest::SearchPage {
            query: "round".to_string(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            cursor: None,
            tag_filter: None,
        },
        LibraryRequest::SearchPage {
            query: String::new(),
            shape_filter: "Round".to_string(),
            gear_filter: "96".to_string(),
            range: RangeFilterWire::default(),
            cursor: Some(1000),
            tag_filter: Some("Favorites".to_string()),
        },
        LibraryRequest::FetchDesignSource { entry_id: 42 },
        LibraryRequest::FetchDesignNative { entry_id: 42 },
    ] {
        assert_eq!(round_trip(&req), req);
    }
}

/// A design record with a non-default value in every field, so a dropped field fails a
/// round-trip.
fn sample_design() -> DesignRecord {
    DesignRecord {
        entry_id: 42,
        title: "Round Brilliant".to_string(),
        url: "https://example.test/diagram/42".to_string(),
        design_id: Some("RB-1".to_string()),
        page_url: "https://example.test/diagram/42".to_string(),
        diagram_image_name: Some("rb.svg".to_string()),
        diagram_image_data: Some(vec![1, 2, 3]),
        competition_diagram: Some("SSC 2002".to_string()),
        lw_ratio: Some("1.00".to_string()),
        refractive_index: Some("2.417".to_string()),
        index_gear: Some("96".to_string()),
        volume: Some("0.65".to_string()),
        facets_count: Some("57".to_string()),
        shape: Some("Round".to_string()),
        designer_info: Some("Capps, Jerry".to_string()),
        // Non-default values throughout so a dropped field fails the round-trip.
        preview_material: Some("Diamond".to_string()),
        hw_ratio: Some("1.00".to_string()),
        tw_ratio: Some("0.53".to_string()),
        uw_ratio: Some("0.16".to_string()),
        pw_ratio: Some("0.43".to_string()),
        cw_ratio: Some("0.14".to_string()),
        symmetry_order: Some("8".to_string()),
        mirror_symmetry: Some(true),
        designer: Some("Capps, Jerry".to_string()),
        source_citation: Some("Lapidary Journal, May 1994, p95".to_string()),
        pdf_file: Some("2002SSCMasters.pdf".to_string()),
        gem_file: Some("USFG-SSC-2020-Novice-1.gem".to_string()),
        shape_category: Some("5".to_string()),
        angle_settings: vec![AngleSettingWire {
            order_index: 0,
            facet: "P1".to_string(),
            angle: "41.0".to_string(),
            index: "96".to_string(),
            notes: "Cut to the sharp meet".to_string(),
            tool_line: Some("Ball 6 mm, 2 mm stroke".to_string()),
            tool: Some("Ball 6 mm".to_string()),
        }],
        attachments: vec![AttachedFileMeta {
            id: 1,
            name: "schedule.pdf".to_string(),
            url: "https://example.test/schedule.pdf".to_string(),
            size: 12_345,
        }],
        version: [1u8; 32],
        frosting: vec![
            FrostedTierWire {
                tier: 0,
                facets: Vec::new(),
            },
            FrostedTierWire {
                tier: 2,
                facets: vec![1, 3],
            },
        ],
        concave_tiers: 2,
        concave_facets: 8,
    }
}

/// the sample design holds a non-default value in every field (`competition_diagram`,
/// the notes and the tool line included), so the round-trip of every response variant catches
/// a dropped field.
#[test]
fn library_response_variants_round_trip() {
    for resp in [
        LibraryResponse::SearchResults {
            items: vec![sample_summary()],
            excluded_for_missing_curves: 0,
            matched_count: 1,
        },
        LibraryResponse::FilterOptions {
            shapes: vec!["Round".to_string()],
            gears: vec!["96".to_string()],
            ranges: AttributeRangesWire {
                ri: (1.4, 2.5),
                lw_ratio: (0.8, 1.5),
                volume: (0.1, 1.0),
                facets: (20, 200),
            },
        },
        LibraryResponse::Design(Box::new(sample_design())),
        LibraryResponse::Attachment {
            name: "schedule.pdf".to_string(),
            content: vec![0xDE, 0xAD, 0xBE, 0xEF],
        },
        LibraryResponse::NotFound,
        LibraryResponse::Error(ErrorMsg {
            code: 1,
            message: "bad filter".to_string(),
            request_id: None,
        }),
        LibraryResponse::SearchResultsPage {
            results: vec![sample_summary()],
            next_cursor: Some(42),
            excluded_for_missing_curves: 0,
        },
        LibraryResponse::SearchResultsPage {
            results: Vec::new(),
            next_cursor: None,
            excluded_for_missing_curves: 0,
        },
        LibraryResponse::DesignSource {
            entry_id: 42,
            file_name: "round-brilliant.asc".to_string(),
            asc_text: "GemCad 5.0\n...\n".to_string(),
            frosting: Vec::new(),
        },
        LibraryResponse::DesignSource {
            entry_id: 43,
            file_name: "frosted.asc".to_string(),
            asc_text: "GemCad 5.0\n...\n".to_string(),
            frosting: vec![FrostedTierWire {
                tier: 3,
                facets: vec![0, 2, 5],
            }],
        },
        LibraryResponse::DesignSourceNotAvailable,
        LibraryResponse::DesignNative {
            entry_id: 42,
            file_name: "scooped.psdd".to_string(),
            content: b"version = 2\n".to_vec(),
        },
        LibraryResponse::DesignNativeNotAvailable,
        LibraryResponse::IncompleteDesign {
            record: Box::new(sample_design()),
            left_out: vec!["design 42, attachment 7".to_string()],
        },
        LibraryResponse::IncompleteFilterOptions {
            shapes: vec!["Round".to_string()],
            gears: Vec::new(),
            ranges: AttributeRangesWire {
                ri: (1.4, 2.5),
                lw_ratio: (0.8, 1.5),
                volume: (0.1, 1.0),
                facets: (20, 200),
            },
            left_out: vec!["design 42, the volume value".to_string()],
        },
    ] {
        assert_eq!(round_trip(&resp), resp);
    }
}

/// the new tail fields of the records survive the wire and are the last field of each type,
/// so an older layout does not decode as the current one.
#[test]
fn the_concave_fields_are_the_tail_of_the_design_record_and_the_angle_row() {
    let design = sample_design();
    let decoded = round_trip(&design);
    assert_eq!((decoded.concave_tiers, decoded.concave_facets), (2, 8));
    assert_eq!(decoded.angle_settings[0].tool.as_deref(), Some("Ball 6 mm"));

    let bytes = postcard::to_allocvec(&design).unwrap();
    assert_eq!(
        &bytes[bytes.len() - 2..],
        &[2, 8],
        "two varint bytes at the end"
    );

    let row = AngleSettingWire {
        order_index: 0,
        facet: String::new(),
        angle: String::new(),
        index: String::new(),
        notes: String::new(),
        tool_line: None,
        tool: Some("Ball".to_string()),
    };
    let row_bytes = postcard::to_allocvec(&row).unwrap();
    assert_eq!(
        &row_bytes[row_bytes.len() - 6..],
        &[1, 4, b'B', b'a', b'l', b'l']
    );
}

/// a [`LibraryRequest::SearchPage`] carries its tag chip, which is the last field.
#[test]
fn a_search_page_request_carries_its_tag_filter_last() {
    let page = |tag_filter: Option<String>| LibraryRequest::SearchPage {
        query: String::new(),
        shape_filter: String::new(),
        gear_filter: String::new(),
        range: RangeFilterWire::default(),
        cursor: Some(5),
        tag_filter,
    };
    let tagged = page(Some("Heirloom".to_string()));
    assert_eq!(round_trip(&tagged), tagged);
    let plain_bytes = postcard::to_allocvec(&page(None)).unwrap();
    let tagged_bytes = postcard::to_allocvec(&tagged).unwrap();
    assert_eq!(plain_bytes.last(), Some(&0), "`None` is the final byte");
    assert_eq!(
        &tagged_bytes[tagged_bytes.len() - 10..],
        &[1, 8, b'H', b'e', b'i', b'r', b'l', b'o', b'o', b'm']
    );
}

/// The first postcard byte of `value`: the index of its variant.
fn first_byte<T: serde::Serialize>(value: &T) -> u8 {
    postcard::to_allocvec(value).unwrap()[0]
}

/// `LibraryRequest` keeps the postcard index of every variant: the module doc rests on
/// "appended at the tail", so a reordered or inserted variant that still round-trips against
/// itself fails here.
#[test]
fn library_request_variants_keep_their_postcard_indices() {
    let requests: [(LibraryRequest, u8); 7] = [
        (
            LibraryRequest::Search {
                query: String::new(),
                shape_filter: String::new(),
                gear_filter: String::new(),
                range: RangeFilterWire::default(),
                order: SortOrderWire::default(),
                tag_filter: None,
            },
            0,
        ),
        (LibraryRequest::FilterOptions, 1),
        (LibraryRequest::FetchDesign { entry_id: 1 }, 2),
        (LibraryRequest::FetchAttachment { attachment_id: 1 }, 3),
        (
            LibraryRequest::SearchPage {
                query: String::new(),
                shape_filter: String::new(),
                gear_filter: String::new(),
                range: RangeFilterWire::default(),
                cursor: None,
                tag_filter: None,
            },
            4,
        ),
        (LibraryRequest::FetchDesignSource { entry_id: 1 }, 5),
        (LibraryRequest::FetchDesignNative { entry_id: 1 }, 6),
    ];
    for (request, index) in &requests {
        assert_eq!(first_byte(request), *index, "{request:?}");
    }
}

/// `LibraryResponse` keeps the postcard index of every variant, for the same reason as
/// [`library_request_variants_keep_their_postcard_indices`].
#[test]
fn library_response_variants_keep_their_postcard_indices() {
    let error = || ErrorMsg {
        code: 1,
        message: String::new(),
        request_id: None,
    };
    let responses: [(LibraryResponse, u8); 13] = [
        (
            LibraryResponse::SearchResults {
                items: Vec::new(),
                excluded_for_missing_curves: 0,
                matched_count: 0,
            },
            0,
        ),
        (
            LibraryResponse::FilterOptions {
                shapes: Vec::new(),
                gears: Vec::new(),
                ranges: AttributeRangesWire {
                    ri: (1.0, 2.0),
                    lw_ratio: (1.0, 2.0),
                    volume: (1.0, 2.0),
                    facets: (1, 2),
                },
            },
            1,
        ),
        (LibraryResponse::Design(Box::new(sample_design())), 2),
        (
            LibraryResponse::Attachment {
                name: String::new(),
                content: Vec::new(),
            },
            3,
        ),
        (LibraryResponse::NotFound, 4),
        (LibraryResponse::Error(error()), 5),
        (
            LibraryResponse::SearchResultsPage {
                results: Vec::new(),
                next_cursor: None,
                excluded_for_missing_curves: 0,
            },
            6,
        ),
        (
            LibraryResponse::DesignSource {
                entry_id: 1,
                file_name: String::new(),
                asc_text: String::new(),
                frosting: Vec::new(),
            },
            7,
        ),
        (LibraryResponse::DesignSourceNotAvailable, 8),
        (
            LibraryResponse::DesignNative {
                entry_id: 1,
                file_name: String::new(),
                content: Vec::new(),
            },
            9,
        ),
        (LibraryResponse::DesignNativeNotAvailable, 10),
        (
            LibraryResponse::IncompleteDesign {
                record: Box::new(sample_design()),
                left_out: Vec::new(),
            },
            11,
        ),
        (
            LibraryResponse::IncompleteFilterOptions {
                shapes: Vec::new(),
                gears: Vec::new(),
                ranges: AttributeRangesWire {
                    ri: (1.0, 2.0),
                    lw_ratio: (1.0, 2.0),
                    volume: (1.0, 2.0),
                    facets: (1, 2),
                },
                left_out: Vec::new(),
            },
            12,
        ),
    ];
    for (response, index) in &responses {
        assert_eq!(first_byte(response), *index, "{response:?}");
    }
}

#[test]
fn client_message_library_round_trips() {
    use crate::messages::ClientMessage;
    let msg = ClientMessage::Library(Box::new(LibraryRequest::FilterOptions));
    assert_eq!(round_trip(&msg), msg);
}

/// A filter with `ri_tolerance`/`include_ignored`/`performance` all set round-trips
/// through a `LibraryRequest::Search`.
#[test]
fn range_filter_wire_with_every_new_field_set_round_trips() {
    let range = RangeFilterWire {
        ri_min: Some(1.4),
        ri_max: Some(2.5),
        lw_min: None,
        lw_max: None,
        volume_min: None,
        volume_max: None,
        facets_min: Some(40),
        facets_max: Some(90),
        ri_tolerance: Some((1.76, 0.02)),
        include_ignored: true,
        performance: vec![
            PerformanceFilterWire {
                metric: PerformanceMetricWire::Windowing,
                bound: PerformanceBoundWire::AtMost(20.0),
                tilt_radius_deg: 37.25,
                aggregate: PerformanceAggregateWire::Worst,
            },
            PerformanceFilterWire {
                metric: PerformanceMetricWire::Brilliance,
                bound: PerformanceBoundWire::AtLeast(55.5),
                tilt_radius_deg: 90.0,
                aggregate: PerformanceAggregateWire::Mean,
            },
        ],
    };

    let req = LibraryRequest::Search {
        query: "round".to_string(),
        shape_filter: "All".to_string(),
        gear_filter: "All".to_string(),
        range,
        order: SortOrderWire::Newest,
        tag_filter: Some("Heirloom".to_string()),
    };
    assert_eq!(round_trip(&req), req);
}

/// Every [`SortOrderWire`] variant round-trips, and the type's default matches
/// [`SortOrderWire::CatalogueOrder`] -- pins the wire encoding for the sort order a
/// [`LibraryRequest::Search`] carries.
#[test]
fn sort_order_wire_every_variant_round_trips_and_defaults_to_catalogue_order() {
    assert_eq!(SortOrderWire::default(), SortOrderWire::CatalogueOrder);
    for order in [
        SortOrderWire::CatalogueOrder,
        SortOrderWire::Title,
        SortOrderWire::Newest,
        SortOrderWire::RecentlyEdited,
    ] {
        assert_eq!(round_trip(&order), order);
    }
}

/// [`LibraryRequest::Search`] round-trips a non-default `order`/`tag_filter` pair untouched,
/// pinned by name here as well as in [`library_request_variants_round_trip`].
#[test]
fn search_request_order_and_tag_filter_round_trip() {
    let req = LibraryRequest::Search {
        query: String::new(),
        shape_filter: "All".to_string(),
        gear_filter: "All".to_string(),
        range: RangeFilterWire::default(),
        order: SortOrderWire::RecentlyEdited,
        tag_filter: Some("Competition".to_string()),
    };
    let decoded = round_trip(&req);
    assert_eq!(decoded, req);
    let LibraryRequest::Search {
        order, tag_filter, ..
    } = decoded
    else {
        panic!("expected Search, got {decoded:?}");
    };
    assert_eq!(order, SortOrderWire::RecentlyEdited);
    assert_eq!(tag_filter.as_deref(), Some("Competition"));
}

/// [`DesignSummary::ignored`] round-trips both settings rather than silently
/// resetting to `false` on decode.
#[test]
fn design_summary_ignored_flag_round_trips_both_settings() {
    for ignored in [false, true] {
        let summary = DesignSummary {
            ignored,
            ..sample_summary()
        };
        let decoded = round_trip(&summary);
        assert_eq!(decoded, summary);
        assert_eq!(decoded.ignored, ignored);
    }
}

/// [`DesignSummary::design_version`] round-trips as its own field: distinct from
/// [`DesignSummary::version`], and not reset or swapped on decode.
#[test]
fn design_summary_design_version_round_trips_independently_of_version() {
    let summary = DesignSummary {
        version: [3u8; 32],
        design_version: [4u8; 32],
        ..sample_summary()
    };
    let decoded = round_trip(&summary);
    assert_eq!(decoded, summary);
    assert_eq!(decoded.version, [3u8; 32]);
    assert_eq!(decoded.design_version, [4u8; 32]);
}

/// A nonzero [`LibraryResponse::SearchResults::excluded_for_missing_curves`]
/// survives the wire (the round-trip test above only exercises `0`, which
/// wouldn't catch a decode that leaves the field at its zero default).
#[test]
fn search_results_exclusion_count_survives_the_wire() {
    let resp = LibraryResponse::SearchResults {
        items: vec![sample_summary()],
        excluded_for_missing_curves: 17,
        matched_count: 1,
    };
    let decoded = round_trip(&resp);
    assert_eq!(decoded, resp);
    let LibraryResponse::SearchResults {
        excluded_for_missing_curves,
        ..
    } = decoded
    else {
        panic!("expected SearchResults, got {decoded:?}");
    };
    assert_eq!(excluded_for_missing_curves, 17);
}

/// The match count of a search reply survives the wire, its largest value included.
#[test]
fn a_search_reply_keeps_its_matched_count_on_the_wire() {
    for matched_count in [0, 12_000, u32::MAX] {
        let resp = LibraryResponse::SearchResults {
            items: vec![sample_summary()],
            excluded_for_missing_curves: 0,
            matched_count,
        };
        assert_eq!(round_trip(&resp), resp);
    }
}

/// [`LibraryRequest::FetchDesignSource`] round-trips its `entry_id`, pinned by name as well
/// as in [`library_request_variants_round_trip`].
#[test]
fn fetch_design_source_request_round_trips() {
    let req = LibraryRequest::FetchDesignSource { entry_id: 7 };
    assert_eq!(round_trip(&req), req);
}

/// [`LibraryResponse::DesignSource`] round-trips every field, including `asc_text` with
/// newlines (a real `.asc` file's shape), pinned by name as well as in
/// [`library_response_variants_round_trip`].
#[test]
fn design_source_response_round_trips() {
    let resp = LibraryResponse::DesignSource {
        entry_id: 7,
        file_name: "test.asc".to_string(),
        asc_text: "GemCad 5.0\nR1  c 41.0 96\n".to_string(),
        frosting: vec![FrostedTierWire {
            tier: 1,
            facets: Vec::new(),
        }],
    };
    assert_eq!(round_trip(&resp), resp);
}

/// The frosting list is the last field of [`LibraryResponse::DesignSource`] (as it is of
/// `DesignRecord`). A design without frosting adds exactly one trailing byte, the empty
/// list's length, and everything before it keeps the layout an older peer wrote. An older
/// message does not decode as the current one, which this pins so a protocol bump stays
/// deliberate (the handshake refuses the version before any library message is read).
#[test]
fn the_frosting_list_is_the_last_field_of_a_design_source_reply() {
    let source = LibraryResponse::DesignSource {
        entry_id: 7,
        file_name: "test.asc".to_string(),
        asc_text: "GemCad 5.0\n".to_string(),
        frosting: Vec::new(),
    };
    let bytes = postcard::to_allocvec(&source).unwrap();
    assert_eq!(bytes.last(), Some(&0), "an empty list is its zero length");
    let v25_layout = &bytes[..bytes.len() - 1];
    assert!(
        postcard::from_bytes::<LibraryResponse>(v25_layout).is_err(),
        "a v25 DesignSource is one list short"
    );

    let frosted = LibraryResponse::DesignSource {
        entry_id: 7,
        file_name: "test.asc".to_string(),
        asc_text: "GemCad 5.0\n".to_string(),
        frosting: vec![FrostedTierWire {
            tier: 2,
            facets: vec![1, 3],
        }],
    };
    let frosted_bytes = postcard::to_allocvec(&frosted).unwrap();
    assert_eq!(
        &frosted_bytes[..v25_layout.len()],
        v25_layout,
        "everything before the list is unchanged"
    );
    assert_eq!(
        &frosted_bytes[v25_layout.len()..],
        // list length 1, tier 2, two facets: 1 and 3.
        &[1, 2, 2, 1, 3]
    );
    assert_eq!(
        postcard::from_bytes::<LibraryResponse>(&frosted_bytes).unwrap(),
        frosted
    );
}

/// [`LibraryResponse::DesignSourceNotAvailable`] round-trips as its own distinct
/// variant, not collapsing onto [`LibraryResponse::NotFound`] -- the two carry
/// different meanings (see [`LibraryResponse::DesignSourceNotAvailable`]'s own doc
/// comment).
#[test]
fn design_source_not_available_round_trips_and_differs_from_not_found() {
    let decoded = round_trip(&LibraryResponse::DesignSourceNotAvailable);
    assert_eq!(decoded, LibraryResponse::DesignSourceNotAvailable);
    assert_ne!(decoded, LibraryResponse::NotFound);
}

/// Same property as [`search_results_exclusion_count_survives_the_wire`], for
/// [`LibraryResponse::SearchResultsPage`] (whose field is currently always `0` in
/// practice).
#[test]
fn search_results_page_exclusion_count_survives_the_wire() {
    let resp = LibraryResponse::SearchResultsPage {
        results: vec![sample_summary()],
        next_cursor: Some(42),
        excluded_for_missing_curves: 3,
    };
    let decoded = round_trip(&resp);
    assert_eq!(decoded, resp);
    let LibraryResponse::SearchResultsPage {
        excluded_for_missing_curves,
        ..
    } = decoded
    else {
        panic!("expected SearchResultsPage, got {decoded:?}");
    };
    assert_eq!(excluded_for_missing_curves, 3);
}

/// [`LibraryRequest::Search`] round-trips for every [`SortOrderWire`] variant
/// crossed with `tag_filter` both `Some` and `None` -- the full
/// combination, on top of the individual cases already covered by
/// [`library_request_variants_round_trip`]/[`search_request_order_and_tag_filter_round_trip`]/
/// [`range_filter_wire_with_every_new_field_set_round_trips`], so no single
/// order/tag-filter pairing is silently unexercised.
#[test]
fn search_request_every_sort_order_and_tag_filter_combination_round_trips() {
    for order in [
        SortOrderWire::CatalogueOrder,
        SortOrderWire::Title,
        SortOrderWire::Newest,
        SortOrderWire::RecentlyEdited,
    ] {
        for tag_filter in [None, Some("Favorites".to_string())] {
            let req = LibraryRequest::Search {
                query: "round".to_string(),
                shape_filter: "All".to_string(),
                gear_filter: "All".to_string(),
                range: RangeFilterWire::default(),
                order,
                tag_filter: tag_filter.clone(),
            };
            assert_eq!(
                round_trip(&req),
                req,
                "order={order:?}, tag_filter={tag_filter:?}"
            );
        }
    }
}

/// Pins [`SortOrderWire`]'s four variants at `postcard` discriminants 0-3, in
/// declaration order -- unlike the round-trip tests above, a renamed/reordered
/// variant that still round-trips against itself would not fail those; this reads
/// the raw encoded byte the way
/// [`crate::messages::stream::tests::cancel_and_library_keep_postcard_discriminants_0_and_1`]
/// pins `ClientMessage`'s own variants.
#[test]
fn sort_order_wire_postcard_discriminants_are_stable() {
    for (order, expected) in [
        (SortOrderWire::CatalogueOrder, 0),
        (SortOrderWire::Title, 1),
        (SortOrderWire::Newest, 2),
        (SortOrderWire::RecentlyEdited, 3),
    ] {
        let bytes = postcard::to_allocvec(&order).unwrap();
        assert_eq!(
            bytes,
            [expected],
            "{order:?} must stay postcard discriminant {expected}"
        );
    }
}
