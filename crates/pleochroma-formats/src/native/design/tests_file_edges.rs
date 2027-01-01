//! Edge cases of the design file reader and writer: numbers the writer refuses, a truncated
//! body, a byte-order mark and a concave tool without a code.

use super::{
    tests::{concave_tier, raw_text, sample},
    *,
};

/// The writer refuses a refractive-index override that is not above 1 and a concave tool that
/// is not positive; the reader opens both.
#[test]
fn the_writer_refuses_numbers_the_reader_accepts() {
    let mut low = sample();
    low.material.refractive_index_override = Some(0.9);
    assert!(matches!(
        to_string(&low),
        Err(DesignFileError::InvalidField {
            field: "material.refractive_index_override",
            ..
        })
    ));
    assert!(parse(&raw_text(&low)).is_ok());

    let mut tool = concave_tier("P8");
    tool.diameter_ratio = 0.0;
    let thin = sample().with_concave_tiers(vec![tool]);
    assert!(matches!(
        to_string(&thin),
        Err(DesignFileError::ConcaveTierMissingGeometry { index: 0 })
    ));
    assert!(parse(&raw_text(&thin)).is_ok());
}

/// A truncated body keeps a readable header, and the version of a newer file is judged first.
#[test]
fn a_truncated_body_keeps_its_header_and_a_newer_version_wins() {
    let text = to_string(&sample()).expect("serializes");
    let cut = text.find("[[tiers]]").expect("the sample has tiers");
    let broken = format!("{}[[tiers]]\nname = ", &text[..cut]);
    assert!(matches!(check_header(&broken), Ok(1)));
    assert!(matches!(parse(&broken), Err(DesignFileError::Parse(_))));
    let newer = broken.replacen("version = 1", "version = 7", 1);
    assert!(matches!(
        check_header(&newer),
        Err(DesignFileError::UnsupportedVersion {
            found: 7,
            supported: DESIGN_VERSION_TARGET_KINDS
        })
    ));
    assert!(matches!(
        parse(&newer),
        Err(DesignFileError::UnsupportedVersion { found: 7, .. })
    ));
}

/// A byte-order mark does not change what a file reads as, and a non-finite `[source]` figure
/// is refused with its field name.
#[test]
fn a_bom_is_skipped_and_a_non_finite_source_figure_is_refused() {
    let text = to_string(&sample()).expect("serializes");
    let with_bom = format!("\u{feff}{text}");
    assert_eq!(
        parse(&with_bom).expect("a BOM is skipped"),
        parse(&text).expect("parses")
    );
    assert_eq!(detect_kind(with_bom.as_bytes()), FileKind::Design);
    let nan = format!("{text}\n[source]\nvol_w3 = nan\n");
    assert!(matches!(
        parse(&nan),
        Err(DesignFileError::InvalidField {
            field: "source.vol_w3",
            ..
        })
    ));
}

#[test]
fn concave_tier_without_a_tool_code_is_refused_not_defaulted() {
    let mut tier = concave_tier("P8");
    tier.tool = String::new();
    let file = sample().with_concave_tiers(vec![tier]);
    assert!(matches!(
        to_string(&file),
        Err(DesignFileError::ConcaveTierMissingGeometry { index: 0 })
    ));
    assert!(matches!(
        parse(&raw_text(&file)),
        Err(DesignFileError::ConcaveTierMissingGeometry { index: 0 })
    ));
}
