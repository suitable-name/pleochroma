use super::*;
use crate::library_record::{ImportPlan, LocalNames, plan_import};
use pleochroma_cut_core::ConstraintTier;
use pleochroma_vault::local::{ImportKind, import_bytes};

mod attachment_metadata;

#[test]
fn the_selected_row_is_found_among_the_rows_shown() {
    let shown = ["a", "b", "c"];
    for (rows, selected, at) in [
        (&shown[..], Some("a"), 0),
        (&shown[..], Some("c"), 2),
        (&shown[..], Some("x"), -1),
        (&shown[..], None, -1),
        (&[][..], Some("a"), -1),
    ] {
        assert_eq!(selected_row(rows, selected), at, "{selected:?}");
    }
}

const SAMPLE_ASC: &str = "GemCad 5.0\n\
g 96 0.0\n\
y 6 y\n\
I 1.72\n\
H Round Trichecker-12\n\
a -41.000000 0.64991234 92 n 1 84 76 68 60\n\
a 41.000000 0.5 92 n T\n";

const NOW: &str = "2026-10-26T10:00:00Z";

fn file(name: &str, bytes: &[u8]) -> AttachedFile {
    AttachedFile {
        name: name.to_owned(),
        url: String::new(),
        content: bytes.to_vec(),
    }
}

/// A stored entry (and its attachments) made the way an import makes one.
fn stored(
    file_name: &str,
    title: &str,
    id: i64,
    shape: &str,
    gear: u32,
) -> (LibraryEntry, Vec<AttachedFile>) {
    let asc = SAMPLE_ASC.replace("Round Trichecker-12", title);
    let imported = import_bytes(
        file_name,
        ImportKind::Asc,
        asc.as_bytes(),
        None,
        |_| {},
        |_| {},
    )
    .unwrap_or_else(|failure| panic!("{failure}"));
    let now_ms = (id as f64).mul_add(10_000.0, 1_700_000_000_000.0);
    let ImportPlan::Store(store) = plan_import(
        imported.parsed,
        None,
        None,
        &LocalNames::default(),
        now_ms,
        true,
    ) else {
        panic!("a new import is stored");
    };
    let mut entry = store.entry;
    entry.item.id = id;
    entry.detail.shape = Some(shape.to_owned());
    entry.detail.index_gear = Some(gear.to_string());
    entry.refresh_item();
    (entry, store.attachments)
}

fn library() -> Vec<LibraryEntry> {
    let mut entries = vec![
        stored("round.asc", "Round Brilliant", 1, "Round", 96).0,
        stored("oval.asc", "Oval Step", 2, "Oval", 64).0,
        stored("heart.asc", "Heart Fancy", 3, "Heart", 96).0,
        stored("cushion.asc", "Concave Cushion", 4, "Cushion", 96).0,
    ];
    entries[1].tags = vec!["gift".to_owned(), "Step".to_owned()];
    entries[2].item.ignored = true;
    entries[3].detail.concave_tiers = 2;
    entries
}

fn titles(entries: &[LibraryEntry], result: &QueryResult) -> Vec<String> {
    result
        .indexes
        .iter()
        .map(|&i| entries[i].item.title.clone())
        .collect()
}

#[test]
fn an_empty_query_lists_everything_but_ignored_designs_newest_first() {
    let entries = library();
    let result = run_query(&entries, &LibraryQuery::default());
    assert_eq!(result.total, 3);
    assert_eq!(
        titles(&entries, &result),
        ["Concave Cushion", "Oval Step", "Round Brilliant"]
    );
    let shown = run_query(
        &entries,
        &LibraryQuery {
            show_ignored: true,
            ..LibraryQuery::default()
        },
    );
    assert_eq!(shown.total, 4);
}

#[test]
fn the_search_box_matches_titles_regardless_of_case() {
    let entries = library();
    let result = run_query(
        &entries,
        &LibraryQuery {
            text: "  OVAL ".to_owned(),
            ..LibraryQuery::default()
        },
    );
    assert_eq!(titles(&entries, &result), ["Oval Step"]);
}

#[test]
fn shape_gear_tag_and_concave_filters_narrow_the_list() {
    let entries = library();
    let by = |query: LibraryQuery| titles(&entries, &run_query(&entries, &query));
    assert_eq!(
        by(LibraryQuery {
            shape: "Round".to_owned(),
            ..LibraryQuery::default()
        }),
        ["Round Brilliant"]
    );
    assert_eq!(
        by(LibraryQuery {
            gear: "96".to_owned(),
            sort: LibrarySort::Title,
            ..LibraryQuery::default()
        }),
        ["Concave Cushion", "Round Brilliant"]
    );
    assert_eq!(
        by(LibraryQuery {
            tag: "GIFT".to_owned(),
            ..LibraryQuery::default()
        }),
        ["Oval Step"]
    );
    assert_eq!(
        by(LibraryQuery {
            tag: ALL.to_owned(),
            shape: ALL.to_owned(),
            gear: ALL.to_owned(),
            ..LibraryQuery::default()
        })
        .len(),
        3,
        "All means no restriction"
    );
    assert_eq!(
        by(LibraryQuery {
            concave_only: true,
            ..LibraryQuery::default()
        }),
        ["Concave Cushion"]
    );
}

#[test]
fn the_sort_orders_follow_the_combo() {
    let entries = library();
    let by = |sort| {
        titles(
            &entries,
            &run_query(
                &entries,
                &LibraryQuery {
                    sort,
                    ..LibraryQuery::default()
                },
            ),
        )
    };
    assert_eq!(
        by(LibrarySort::Title),
        ["Concave Cushion", "Oval Step", "Round Brilliant"]
    );
    assert_eq!(
        by(LibrarySort::OldestFirst),
        ["Round Brilliant", "Oval Step", "Concave Cushion"]
    );
    assert_eq!(LibrarySort::from_index(2), LibrarySort::Title);
    assert_eq!(LibrarySort::from_index(-1), LibrarySort::RecentlyAdded);
    assert_eq!(LibrarySort::from_index(40), LibrarySort::RecentlyAdded);
    assert_eq!(
        LibrarySort::ALL.map(LibrarySort::label),
        [
            "Recently Added",
            "Recently Edited",
            "Title A-Z",
            "Oldest First"
        ]
    );
}

/// The in-memory title order is the SQL one: an accented Latin letter sorts as its base letter.
#[test]
fn the_title_order_ignores_the_accents_of_latin_letters() {
    let mut entries = vec![
        stored("a.asc", "Zircon", 1, "Round", 96).0,
        stored("b.asc", "Emeraude", 2, "Round", 96).0,
        stored("c.asc", "Emerald", 3, "Round", 96).0,
        stored("d.asc", "Opal", 4, "Round", 96).0,
    ];
    entries[1].item.title = "\u{c9}meraude".to_owned();
    let result = run_query(
        &entries,
        &LibraryQuery {
            sort: LibrarySort::Title,
            ..LibraryQuery::default()
        },
    );
    assert_eq!(
        titles(&entries, &result),
        ["Emerald", "\u{c9}meraude", "Opal", "Zircon"]
    );
}

/// Kept records answer every query as the entries themselves do.
#[test]
fn queries_on_kept_records_equal_queries_on_the_entries() {
    let entries = library();
    let records = search_records(&entries);
    assert_eq!(records.len(), entries.len());
    for query in [
        LibraryQuery::default(),
        LibraryQuery {
            text: "oval".to_owned(),
            ..LibraryQuery::default()
        },
        LibraryQuery {
            show_ignored: true,
            sort: LibrarySort::Title,
            ..LibraryQuery::default()
        },
    ] {
        assert_eq!(run_query_in(&records, &query), run_query(&entries, &query));
    }
}

#[test]
fn the_filter_options_are_distinct_and_sorted() {
    let mut entries = library();
    entries.push(stored("round2.asc", "Another Round", 5, "round", 96).0);
    entries[4].tags = vec!["gift".to_owned()];
    let options = filter_options(&entries);
    assert_eq!(options.shapes, ["Cushion", "Heart", "Oval", "Round"]);
    assert_eq!(options.gears, ["64", "96"]);
    assert_eq!(options.tags, ["gift", "Step"]);
    let items = combo_items(&options.gears, "All Gears");
    assert_eq!(items, ["All Gears", "64", "96"]);
    assert_eq!(combo_index(&options.gears, "96"), 2);
    assert_eq!(combo_index(&options.gears, "12"), 0);
    assert_eq!(combo_value(&options.gears, 0), "");
    assert_eq!(combo_value(&options.gears, 2), "96");
    assert_eq!(combo_value(&options.gears, 9), "");
    assert_eq!(combo_value(&options.gears, -1), "");
}

#[test]
fn each_filter_list_names_itself_in_its_first_entry() {
    let values = ["Round".to_owned()];
    assert_eq!(combo_items(&values, "All Shapes"), ["All Shapes", "Round"]);
    assert_eq!(combo_index(&values, "Round"), 1);
    assert_eq!(combo_index(&values, "gone"), 0);
    assert_eq!(combo_value(&values, 0), "");
}

#[test]
fn a_gear_of_96_point_0_is_96() {
    assert_eq!(gear_of("96"), Some(96));
    assert_eq!(gear_of(" 96.0 "), Some(96));
    assert_eq!(gear_of("ninety"), None);
}

#[test]
fn a_row_names_what_the_file_states() {
    let (mut entry, _) = stored("round.asc", "Round Brilliant", 1, "Round", 96);
    entry.detail.refractive_index = Some("1.54".to_owned());
    entry.detail.lw_ratio = Some("1.0000000001".to_owned());
    entry.detail.facets_count = Some("57".to_owned());
    entry.detail.concave_tiers = 1;
    entry.tags = vec!["a".to_owned(), "b".to_owned()];
    entry.refresh_item();
    let row = row_text(&entry);
    assert_eq!(row.title, "Round Brilliant");
    assert_eq!(
        row.subtitle,
        "Round \u{b7} Gear 96 \u{b7} RI 1.540 \u{b7} L/W 1.00 \u{b7} 57 facets \u{b7} Concave"
    );
    assert_eq!(row.tags, "a, b");
    assert_eq!(short_number("not a number", 2), "not a number");
    assert_eq!(short_number("2", 2), "2.00");
}

#[test]
fn editing_the_detail_changes_the_listing_and_keeps_the_id() {
    let (mut entry, _) = stored("round.asc", "Round Brilliant", 7, "Round", 96);
    let mut fields = detail_fields(&entry);
    fields.title = "  New Title ".to_owned();
    fields.designer = "Capps, Jerry".to_owned();
    fields.citation = "Lapidary Journal".to_owned();
    fields.shape = "Oval".to_owned();
    fields.ri = "1.62".to_owned();
    fields.tags = " b, a ,b,".to_owned();
    fields.ignored = true;
    apply_detail_edit(&mut entry, &fields).unwrap();
    assert_eq!(entry.item.title, "New Title");
    assert_eq!(
        entry.detail.designer_info.as_deref(),
        Some("Capps, Jerry; Lapidary Journal")
    );
    assert_eq!(entry.item.shape.as_deref(), Some("Oval"));
    assert_eq!(entry.item.refractive_index.as_deref(), Some("1.62"));
    assert_eq!(entry.tags, ["a", "b"]);
    assert!(entry.item.ignored);
    assert_eq!(entry.item.id, 7);
    assert_eq!(entry.item.url, "local://round.asc");
}

/// The three figures of the pane take a decimal comma and a calculation, and what is stored
/// can be read with a point.
#[test]
fn the_detail_pane_reads_a_decimal_comma_and_stores_a_point() {
    let (mut entry, _) = stored("round.asc", "Round Brilliant", 7, "Round", 96);
    let fields = detail_fields(&entry);
    let with = |change: &dyn Fn(&mut DetailFields)| {
        let mut next = fields.clone();
        change(&mut next);
        next
    };
    for (ri, held) in [
        ("1,76", Some("1.76")),
        ("1.760", Some("1.760")),
        ("1,5 + 0,04", Some("1.54")),
        ("", None),
    ] {
        apply_detail_edit(&mut entry, &with(&|f| f.ri = ri.to_owned())).unwrap();
        assert_eq!(entry.detail.refractive_index.as_deref(), held, "{ri}");
    }
    apply_detail_edit(&mut entry, &with(&|f| f.lw = "3/2".to_owned())).unwrap();
    assert_eq!(entry.detail.lw_ratio.as_deref(), Some("1.5"));
    apply_detail_edit(&mut entry, &with(&|f| f.volume = "0,7".to_owned())).unwrap();
    assert_eq!(entry.detail.volume.as_deref(), Some("0.7"));

    for ri in ["9", "0,9", "abc", "inf", "1,5 + 0.04"] {
        let mut copy = entry.clone();
        let said = apply_detail_edit(&mut copy, &with(&|f| f.ri = ri.to_owned()));
        assert_eq!(
            said,
            Err("Refractive index must be a number from 1 to 5.".to_owned()),
            "{ri}"
        );
        assert_eq!(
            copy.detail.refractive_index, entry.detail.refractive_index,
            "{ri}"
        );
        assert_eq!(copy.detail.volume, entry.detail.volume, "{ri}");
    }
}

/// What the owner changes in the pane is kept by a re-import; what the pane showed and was saved
/// as it was is not (the number fields are shown rounded).
#[test]
fn an_edit_records_the_fields_it_changes_as_hand_edits() {
    let (mut entry, _) = stored("round.asc", "Round Brilliant", 1, "Round", 96);
    entry.detail.lw_ratio = Some("1.23456".to_owned());
    entry.detail.volume = Some("0.70123".to_owned());
    let mut fields = detail_fields(&entry);
    fields.tags = "gift".to_owned();
    apply_detail_edit(&mut entry, &fields).unwrap();
    assert_eq!(
        entry.hand_edits,
        FieldSet::EMPTY,
        "tags and marks are no fields"
    );

    fields.title = "Renamed".to_owned();
    fields.shape = "Oval".to_owned();
    fields.designer = "Capps".to_owned();
    apply_detail_edit(&mut entry, &fields).unwrap();
    for field in [
        FieldSet::TITLE,
        FieldSet::SHAPE,
        FieldSet::DESIGNER,
        FieldSet::DESIGNER_INFO,
    ] {
        assert!(entry.hand_edits.contains(field), "{field:?}");
    }
    for field in [
        FieldSet::REFRACTIVE_INDEX,
        FieldSet::LW_RATIO,
        FieldSet::VOLUME,
        FieldSet::SOURCE_CITATION,
    ] {
        assert!(!entry.hand_edits.contains(field), "{field:?}");
    }

    // A cleared field is an edit too, and a new one adds to the set.
    fields.ri = "1.62".to_owned();
    fields.designer = String::new();
    apply_detail_edit(&mut entry, &fields).unwrap();
    assert!(entry.hand_edits.contains(FieldSet::REFRACTIVE_INDEX));
    assert!(
        entry.hand_edits.contains(FieldSet::TITLE),
        "earlier edits stay"
    );
}

#[test]
fn a_refused_edit_leaves_the_hand_edits_alone() {
    let (mut entry, _) = stored("round.asc", "Round Brilliant", 1, "Round", 96);
    let mut fields = detail_fields(&entry);
    fields.title = "Renamed".to_owned();
    fields.ri = "9".to_owned();
    assert!(apply_detail_edit(&mut entry, &fields).is_err());
    assert_eq!(entry.hand_edits, FieldSet::EMPTY);
}

#[test]
fn a_hand_written_designer_line_survives_an_edit_of_another_field() {
    let (mut entry, _) = stored("round.asc", "Round Brilliant", 1, "Round", 96);
    entry.detail.designer = Some("Capps".to_owned());
    entry.detail.designer_info = Some("Hand Written Line".to_owned());
    let mut fields = detail_fields(&entry);
    fields.title = "Renamed".to_owned();
    apply_detail_edit(&mut entry, &fields).unwrap();
    assert_eq!(
        entry.detail.designer_info.as_deref(),
        Some("Hand Written Line")
    );
    fields.designer = String::new();
    apply_detail_edit(&mut entry, &fields).unwrap();
    assert_eq!(entry.detail.designer_info, None, "no designer, no line");
}

#[test]
fn a_refused_edit_changes_nothing() {
    let (mut entry, _) = stored("round.asc", "Round Brilliant", 1, "Round", 96);
    let before = detail_fields(&entry);
    let mut fields = before.clone();
    fields.title = "   ".to_owned();
    assert!(apply_detail_edit(&mut entry, &fields).is_err());
    fields.title = "Fine".to_owned();
    fields.ri = "9".to_owned();
    let refusal = apply_detail_edit(&mut entry, &fields).unwrap_err();
    assert!(refusal.contains("Refractive index"), "{refusal}");
    fields.ri = String::new();
    fields.lw = "wide".to_owned();
    assert!(apply_detail_edit(&mut entry, &fields).is_err());
    fields.lw = String::new();
    fields.volume = "-2".to_owned();
    assert!(apply_detail_edit(&mut entry, &fields).is_err());
    assert_eq!(detail_fields(&entry), before);
}

#[test]
fn the_info_lines_leave_out_what_the_file_does_not_state() {
    let (mut entry, _) = stored("round.asc", "Round Brilliant", 1, "Round", 96);
    entry.detail.symmetry_order = Some("8".to_owned());
    entry.detail.mirror_symmetry = Some(true);
    entry.detail.hw_ratio = Some("0.6234".to_owned());
    entry.detail.cw_ratio = Some("0.3".to_owned());
    let info = detail_info(&entry);
    assert!(info.contains("Gear: 96"), "{info}");
    assert!(info.contains("Symmetry: 8-fold, mirror"), "{info}");
    assert!(
        info.contains("Proportions: H/W 0.62 \u{b7} C/W 0.30"),
        "{info}"
    );
    assert!(info.contains("Design File: round.asc"), "{info}");
    assert!(info.contains("Added: 2023-11-14"), "{info}");
    assert!(!info.contains("Concave"), "{info}");
}

mod export;
