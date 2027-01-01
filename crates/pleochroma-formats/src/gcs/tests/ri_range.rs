//! The designer's refractive-index range through the `.gcs` reader and writer.

use super::{gcs_octabar_x_excerpt, octagon_schedule};
use crate::{
    gcs::{gcs_ri_range_choice, parse_gcs, to_gcs_string, to_gcs_string_with_ri_range},
    native::design::RiRangeChoice,
};

#[test]
fn the_import_reads_the_stated_range_as_the_designers() {
    let Some(text) = gcs_octabar_x_excerpt() else {
        return;
    };
    let design = parse_gcs(&text).expect("parses");
    match gcs_ri_range_choice(&design) {
        RiRangeChoice::Designer { low, high } => {
            assert!((low - 1.7).abs() < 1e-12, "{low}");
            let high = high.expect("the file states ri_max");
            assert!((high - 2.15).abs() < 1e-6, "{high}");
        }
        other => panic!("expected the designer's range, got {other:?}"),
    }
}

#[test]
fn the_import_states_no_range_without_a_usable_ri_min() {
    let with_info = |attributes: &str| {
        let text = format!(
            "<GemCutStudio version=\"1000\"><index gear=\"64\"/>\
             <tier angle=\"0\" depth=\"1\"><facet index_angle=\"0\" nx=\"0\" ny=\"0\" nz=\"1\"/></tier>\
             <info title=\"t\"{attributes}/></GemCutStudio>"
        );
        gcs_ri_range_choice(&parse_gcs(&text).expect("parses"))
    };
    assert_eq!(with_info(""), RiRangeChoice::Off);
    assert_eq!(with_info(" ri_max=\"2.1\""), RiRangeChoice::Off);
    assert_eq!(
        with_info(" ri_min=\"junk\" ri_max=\"2.1\""),
        RiRangeChoice::Off
    );
    assert_eq!(
        with_info(" ri_min=\"1.6\""),
        RiRangeChoice::Designer {
            low: 1.6,
            high: None
        }
    );
    assert_eq!(
        with_info(" ri_min=\"1.6\" ri_max=\"1.5\""),
        RiRangeChoice::Designer {
            low: 1.6,
            high: None
        },
        "a high end below the low end is dropped"
    );
}

#[test]
fn the_writer_carries_a_designers_range_and_nothing_else() {
    let schedule = octagon_schedule();
    let plain = to_gcs_string(&schedule).expect("writable");
    assert!(!plain.contains("ri_min") && !plain.contains("ri_max"));

    let write = |choice| to_gcs_string_with_ri_range(&schedule, &[], choice).expect("writable");
    assert_eq!(write(RiRangeChoice::Off), plain, "Off writes the same text");
    assert_eq!(
        write(RiRangeChoice::Estimate),
        plain,
        "an estimate is never written into a .gcs"
    );

    let both = write(RiRangeChoice::Designer {
        low: 1.7,
        high: Some(2.15),
    });
    assert!(both.contains("ri_min=\"1.7\"") && both.contains("ri_max=\"2.15\""));
    assert_eq!(
        gcs_ri_range_choice(&parse_gcs(&both).expect("the writer's output parses")),
        RiRangeChoice::Designer {
            low: 1.7,
            high: Some(2.15)
        },
        "the range survives a write and a read"
    );

    let low_only = write(RiRangeChoice::Designer {
        low: 1.63,
        high: None,
    });
    // A low end of zero or below and a high end below the low end would not read back as
    // stated, so they are not written.
    let no_low = write(RiRangeChoice::Designer {
        low: 0.0,
        high: Some(2.0),
    });
    assert!(!no_low.contains("ri_min") && !no_low.contains("ri_max"));
    let inverted = write(RiRangeChoice::Designer {
        low: 1.7,
        high: Some(1.5),
    });
    assert!(inverted.contains("ri_min=\"1.7\"") && !inverted.contains("ri_max"));

    assert!(low_only.contains("ri_min=\"1.63\"") && !low_only.contains("ri_max"));
    assert_eq!(
        gcs_ri_range_choice(&parse_gcs(&low_only).expect("parses")),
        RiRangeChoice::Designer {
            low: 1.63,
            high: None
        }
    );
}
