//! The RI range a `.gcs` states, as it reaches the design that opens (apart from
//! `loading/design.rs` to keep that file under the length limit).

use super::*;

/// A `.gcs` that states an RI range, as the importer attaches it.
fn gcs_stating(choice: RiRangeChoice) -> Vec<u8> {
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let schedule = design.to_asc_schedule().expect("the design exports");
    pleochroma_formats::gcs::to_gcs_string_with_ri_range(&schedule, &[], choice)
        .expect("the schedule writes as .gcs")
        .into_bytes()
}

/// The range a `.gcs` states, with its tolerance for the text round trip.
fn assert_designer_range(choice: RiRangeChoice, low: f64, high: Option<f64>) {
    match choice {
        RiRangeChoice::Designer {
            low: got_low,
            high: got_high,
        } => {
            assert!((got_low - low).abs() < 1e-9, "{choice:?}");
            assert_eq!(got_high.is_some(), high.is_some(), "{choice:?}");
            if let (Some(got), Some(want)) = (got_high, high) {
                assert!((got - want).abs() < 1e-9, "{choice:?}");
            }
        }
        other => panic!("expected the designer's range, got {other:?}"),
    }
}

/// A library import of a `.gcs` attaches the converted `.asc` first and the `.gcs` beside it:
/// the design that opens carries the range the `.gcs` states.
#[test]
fn a_library_design_from_a_gcs_with_an_ri_range_opens_with_that_range() {
    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: "rb.asc".to_string(),
        url: String::new(),
        content: ASC_TEXT.as_bytes().to_vec(),
    });
    full.attached_files.push(AttachedFile {
        name: "rb.gcs".to_string(),
        url: String::new(),
        content: gcs_stating(RiRangeChoice::Designer {
            low: 1.7,
            high: Some(2.15),
        }),
    });
    let loaded = design_from_full_record(&full).expect("opens");
    assert_designer_range(loaded.metadata.ri_range_choice(), 1.7, Some(2.15));

    // A `.gcs` that states only the low end is an open-ended range.
    full.attached_files[1].content = gcs_stating(RiRangeChoice::Designer {
        low: 1.63,
        high: None,
    });
    let loaded = design_from_full_record(&full).expect("opens");
    assert_designer_range(loaded.metadata.ri_range_choice(), 1.63, None);
}

/// A `.gcs` alone (no converted `.asc` beside it) carries its range in too.
#[test]
fn a_gcs_only_record_carries_its_ri_range() {
    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: "rb.gcs".to_string(),
        url: String::new(),
        content: gcs_stating(RiRangeChoice::Designer {
            low: 1.7,
            high: Some(2.15),
        }),
    });
    let loaded = design_from_full_record(&full).expect("opens");
    assert_designer_range(loaded.metadata.ri_range_choice(), 1.7, Some(2.15));
}

/// A `.gcs` that states no range, and a record with no `.gcs`, leave the choice Off; the
/// estimate is never written by an import.
#[test]
fn no_stated_range_leaves_the_choice_off() {
    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: "rb.gcs".to_string(),
        url: String::new(),
        content: gcs_stating(RiRangeChoice::Off),
    });
    let loaded = design_from_full_record(&full).expect("opens");
    assert_eq!(loaded.metadata.ri_range_choice(), RiRangeChoice::Off);

    let mut plain = empty_full_record();
    plain.attached_files.push(AttachedFile {
        name: "design.asc".to_string(),
        url: String::new(),
        content: ASC_TEXT.as_bytes().to_vec(),
    });
    let loaded = design_from_full_record(&plain).expect("opens");
    assert_eq!(loaded.metadata.ri_range_choice(), RiRangeChoice::Off);
}

/// The one parse that converts a `.gcs` gives its range.
#[test]
fn a_gcs_that_opens_is_not_parsed_again_for_its_range() {
    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: "rb.gcs".to_string(),
        url: String::new(),
        content: gcs_stating(RiRangeChoice::Designer {
            low: 1.7,
            high: Some(2.15),
        }),
    });
    let readers = Readers {
        gcs_range: |_| panic!("parsed again"),
        ..READERS
    };
    let attached = load_with(&full, &readers).expect("opens");
    assert_designer_range(attached.loaded.metadata.ri_range_choice(), 1.7, Some(2.15));
}

/// Only the editor's load asks the `.gcs` beside an `.asc`; a design file states its own range.
#[test]
fn the_plane_resolver_does_not_look_for_a_range() {
    use crate::gui::batch::test_records::design_file_text;
    use pleochroma_cut_core::material::MaterialSelection;

    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: "rb.asc".to_string(),
        url: String::new(),
        content: ASC_TEXT.as_bytes().to_vec(),
    });
    full.attached_files.push(AttachedFile {
        name: "rb.gcs".to_string(),
        url: String::new(),
        content: gcs_stating(RiRangeChoice::Designer {
            low: 1.7,
            high: Some(2.15),
        }),
    });
    let readers = Readers {
        gcs_range: |_| panic!("asked"),
        ..READERS
    };

    let Some(Ok(resolved)) = design_from_attachment(&full, &readers) else {
        panic!("the .asc opens");
    };
    assert_eq!(resolved.loaded.metadata.ri_range_choice(), RiRangeChoice::Off);

    let loaded = load_catalogue_design(&full).expect("opens").loaded;
    assert_designer_range(loaded.metadata.ri_range_choice(), 1.7, Some(2.15));

    full.attached_files.push(AttachedFile {
        name: "rb.psdd".to_string(),
        url: String::new(),
        content: design_file_text(MaterialSelection::none(), None, None).into_bytes(),
    });
    let native = load_with(&full, &readers).expect("opens").loaded;
    assert_eq!(native.metadata.ri_range_choice(), RiRangeChoice::Off);
}

/// Bytes that are no `.gcs` state no range and never panic.
#[test]
fn gcs_bytes_that_do_not_read_state_no_range() {
    assert_eq!(gcs_bytes_ri_range(b"not a gcs"), RiRangeChoice::Off);
    assert_eq!(gcs_bytes_ri_range(&[]), RiRangeChoice::Off);
}
