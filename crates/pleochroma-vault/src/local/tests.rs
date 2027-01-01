//! Tests of the local `.asc` import and of the schedule rebuilt from a stored angle table.

use super::*;

/// The one-pavilion-tier, one-table-tier `.asc` the import tests of this module share.
pub(super) const SAMPLE_ASC: &str = "GemCad 5.0\n\
g 96 0.0\n\
y 6 y\n\
I 1.72\n\
H Round Trichecker-12\n\
a -41.000000 0.64991234 92 n 1 84 76 68 60\n\
a 41.000000 0.5 92 n T\n";

#[test]
fn import_asc_parses_headers_into_title_and_tiers_into_angle_settings() {
    let imported = import_asc("trichecker.asc", SAMPLE_ASC, None).expect("valid .asc");
    assert_eq!(imported.entry.title, "Round Trichecker-12");
    assert_eq!(imported.entry.url, "local://trichecker.asc");
    assert_eq!(imported.detail.angle_settings_table.len(), 2);
    assert_eq!(imported.detail.angle_settings_table[0].facet, "P1");
    // A pavilion tier keeps the sign of its angle; a crown tier has none.
    assert_eq!(imported.detail.angle_settings_table[0].angle, "-41\u{b0}");
    assert_eq!(imported.detail.angle_settings_table[1].angle, "41\u{b0}");
    // No girdle tier: the bare plane count.
    let planes = asc::parse_asc(SAMPLE_ASC)
        .expect("valid .asc")
        .facet_plane_count();
    assert_eq!(
        imported.detail.facets_count.as_deref(),
        Some(planes.to_string().as_str())
    );
    assert_eq!(imported.detail.refractive_index.as_deref(), Some("1.72"));
    assert_eq!(imported.detail.index_gear.as_deref(), Some("96"));
    assert_eq!(imported.detail.attached_files.len(), 1);
    assert_eq!(imported.detail.attached_files[0].name, "trichecker.asc");
}

#[test]
fn import_asc_rejects_invalid_content() {
    assert!(import_asc("bad.asc", "not an asc file", None).is_err());
}

/// A `.asc` as `GemCad` for Windows writes it: a Windows-1252 `e`-acute and degree
/// sign (bytes `0xE9`, `0xB0`) in the header, which are not valid UTF-8.
fn windows_1252_asc_bytes() -> Vec<u8> {
    b"GemCad 5.0\ng 96 0.0\ny 6 y\nI 1.72\nH Caf\xE9 \xB0 Round\n\
a -41.000000 0.64991234 92 n 1 84 76 68 60\n\
a 41.000000 0.5 92 n T\n"
        .to_vec()
}

#[test]
fn import_asc_bytes_attaches_the_original_bytes_and_parses_the_decoded_text() {
    let raw = windows_1252_asc_bytes();
    assert!(
        std::str::from_utf8(&raw).is_err(),
        "the fixture must not be valid UTF-8"
    );
    let imported = import_asc_bytes("cafe.asc", &raw, None).expect("valid .asc");
    assert_eq!(imported.entry.title, "Caf\u{e9} \u{b0} Round");
    assert_eq!(imported.detail.attached_files.len(), 1);
    assert_eq!(
        imported.detail.attached_files[0].content, raw,
        "the attachment must be the file's bytes, not a UTF-8 re-encoding"
    );
    assert_eq!(
        asc::decode_asc_bytes(&imported.detail.attached_files[0].content),
        "GemCad 5.0\ng 96 0.0\ny 6 y\nI 1.72\nH Caf\u{e9} \u{b0} Round\n\
a -41.000000 0.64991234 92 n 1 84 76 68 60\n\
a 41.000000 0.5 92 n T\n"
    );
}

#[test]
fn import_asc_bytes_keeps_a_byte_order_mark_and_classic_mac_line_endings_in_the_attachment() {
    let mut raw = vec![0xEF, 0xBB, 0xBF];
    raw.extend_from_slice(SAMPLE_ASC.replace('\n', "\r").as_bytes());
    let imported = import_asc_bytes("mac.asc", &raw, None).expect("valid .asc");
    assert_eq!(imported.entry.title, "Round Trichecker-12");
    assert_eq!(imported.detail.attached_files[0].content, raw);
}

#[test]
fn import_asc_attaches_the_utf8_encoding_of_the_text() {
    let imported = import_asc("trichecker.asc", SAMPLE_ASC, None).expect("valid .asc");
    assert_eq!(
        imported.detail.attached_files[0].content,
        SAMPLE_ASC.as_bytes()
    );
}

#[test]
fn import_asc_has_no_provenance_without_a_source_entry_footnote() {
    let imported = import_asc("trichecker.asc", SAMPLE_ASC, None).expect("valid .asc");
    assert_eq!(imported.derived_from_entry_id, None);
}

#[test]
fn import_asc_recovers_provenance_from_a_source_entry_footnote() {
    let text = format!("{SAMPLE_ASC}F {}\n", format_source_entry_footnote(42));
    let imported = import_asc("trichecker.asc", &text, None).expect("valid .asc");
    assert_eq!(imported.derived_from_entry_id, Some(42));
}

#[test]
fn parse_source_entry_footnote_ignores_unrelated_footnotes_and_garbage() {
    assert_eq!(
        parse_source_entry_footnote(&["Cut to TCP".to_string()]),
        None
    );
    assert_eq!(
        parse_source_entry_footnote(&[format!("{SOURCE_ENTRY_FOOTNOTE_PREFIX}not-a-number")]),
        None
    );
    assert_eq!(
        parse_source_entry_footnote(&[format_source_entry_footnote(7)]),
        Some(7)
    );
}

#[test]
fn import_asc_attaches_a_design_file_as_a_second_attached_file() {
    let design_bytes = b"format = \"pleochroma-design\"\n";
    let imported = import_asc(
        "trichecker.asc",
        SAMPLE_ASC,
        Some(("trichecker.psdd", design_bytes)),
    )
    .expect("valid .asc");
    assert_eq!(imported.detail.attached_files.len(), 2);
    assert_eq!(imported.detail.attached_files[0].name, "trichecker.asc");
    assert_eq!(imported.detail.attached_files[1].name, "trichecker.psdd");
    assert_eq!(imported.detail.attached_files[1].content, design_bytes);
}

fn table_row(facet: &str, angle: &str, index: &str) -> AngleSetting {
    AngleSetting {
        facet: facet.to_string(),
        angle: angle.to_string(),
        index: index.to_string(),
        ..Default::default()
    }
}

fn checked_input<'a>(
    refractive_index: Option<&'a str>,
    index_gear: Option<&'a str>,
    angle_settings: &'a [AngleSetting],
) -> ReconstructInput<'a> {
    ReconstructInput {
        title: "Checked",
        refractive_index,
        fallback_refractive_index: 1.54,
        index_gear,
        symmetry_order: Some("4"),
        mirror: Some(true),
        angle_settings,
    }
}

/// The schedule rebuilt from a one-row angle table titled "Checked".
fn rebuilt_checked_schedule() -> AscSchedule {
    let rows = [table_row("T", "0", "0, 24")];
    reconstruct_asc_schedule_checked(&checked_input(Some("1.76"), Some("96"), &rows))
        .expect("the table reads")
        .expect("a row gives a schedule")
        .schedule
}

#[test]
fn the_files_of_a_rebuilt_design_do_not_change() {
    let schedule = rebuilt_checked_schedule();
    assert_eq!(
        schedule.headers,
        [
            "RECONSTRUCTED -- mast distances are solved, not original -- exported from a \
             stored angle/index table, not an original .asc file -- mast distances and \
             index-wheel/symmetry metadata beyond the gear-tooth count were not part of that \
             table and are placeholders",
            "Checked",
        ]
    );
}

#[test]
fn an_imported_rebuilt_schedule_is_listed_under_its_title() {
    let listed = |schedule: &AscSchedule| {
        let text = asc::to_asc_string(schedule).expect("the schedule writes");
        let imported = import_asc("checked.asc", &text, None).expect("the text imports");
        imported.entry.title
    };
    let mut schedule = rebuilt_checked_schedule();
    assert_eq!(listed(&schedule), "Checked");
    // Only the marker is left, so the file name stands in.
    schedule.headers.truncate(1);
    assert_eq!(listed(&schedule), "checked");
}

#[test]
fn reconstruct_asc_schedule_round_trips_through_to_asc_string() {
    let settings = [AngleSetting {
        order_index: 0,
        facet: "T".to_string(),
        angle: "0\u{b0}".to_string(),
        index: "0, 24, 48, 72".to_string(),
        notes: String::new(),
        ..Default::default()
    }];
    let schedule =
        reconstruct_asc_schedule_checked(&checked_input(Some("1.76"), Some("96"), &settings))
            .expect("must not error")
            .expect("non-empty angle settings must produce a schedule")
            .schedule;
    assert!(schedule.headers[0].starts_with("RECONSTRUCTED"));
    assert_eq!(schedule.tiers.len(), 1);
    assert_eq!(schedule.tiers[0].indices, vec![0.0, 24.0, 48.0, 72.0]);

    let text = asc::to_asc_string(&schedule).expect("facet name \"T\" has no whitespace");
    let reparsed = asc::parse_asc(&text).expect("reconstructed schedule must re-parse");
    assert_eq!(reparsed.tiers.len(), 1);
}

#[test]
fn reconstruct_asc_schedule_returns_none_for_no_angle_settings() {
    assert!(
        reconstruct_asc_schedule_checked(&checked_input(None, None, &[]))
            .expect("must not error")
            .is_none()
    );
}

/// Scraped index-wheel text separates its indices with `-`, as in
/// `"96-08-16-24-32-40-48-56-64-72-80-88"`.
#[test]
fn reconstruct_asc_schedule_splits_hyphen_separated_indices() {
    let settings = [AngleSetting {
        order_index: 0,
        facet: "C1".to_string(),
        angle: "41\u{b0}".to_string(),
        index: "96-08-16-24-32-40-48-56-64-72-80-88".to_string(),
        notes: String::new(),
        ..Default::default()
    }];
    let schedule =
        reconstruct_asc_schedule_checked(&checked_input(Some("1.76"), Some("96"), &settings))
            .expect("must not error")
            .expect("non-empty angle settings must produce a schedule")
            .schedule;
    assert_eq!(
        schedule.tiers[0].indices,
        vec![
            96.0, 8.0, 16.0, 24.0, 32.0, 40.0, 48.0, 56.0, 64.0, 72.0, 80.0, 88.0
        ]
    );
}

/// A leading `-` is the sign of a negative index, not a range separator.
#[test]
fn reconstruct_asc_schedule_keeps_the_sign_of_an_index() {
    let settings = [table_row("C1", "41\u{b0}", "-3, 5; -96-08 12")];
    let found =
        reconstruct_asc_schedule_checked(&checked_input(Some("1.76"), Some("96"), &settings))
            .expect("must not error")
            .expect("one flat row");
    assert_eq!(
        found.schedule.tiers[0].indices,
        vec![-3.0, 5.0, -96.0, 8.0, 12.0]
    );
    assert!(
        found.schedule.warnings.is_empty(),
        "every entry was a number"
    );
}

/// An index that is not a number is named in the schedule's warnings, not dropped silently.
#[test]
fn reconstruct_asc_schedule_reports_an_unparsable_index() {
    let settings = [table_row("C1", "41\u{b0}", "12, x7, 24, NaN, -")];
    let found =
        reconstruct_asc_schedule_checked(&checked_input(Some("1.76"), Some("96"), &settings))
            .expect("must not error")
            .expect("one flat row");
    assert_eq!(found.schedule.tiers[0].indices, vec![12.0, 24.0]);
    assert_eq!(found.schedule.warnings.len(), 2, "x7 and NaN are reported");
    assert!(found.schedule.warnings[0].contains("x7"));
    assert!(found.schedule.warnings[1].contains("NaN"));
}

/// An unparsable tier angle is a hard error naming the tier, never a silent `0.0`.
#[test]
fn reconstruct_asc_schedule_errors_on_an_unparsable_angle_naming_the_tier() {
    let settings = [AngleSetting {
        order_index: 3,
        facet: "P2".to_string(),
        angle: "not-a-number".to_string(),
        index: "0".to_string(),
        notes: String::new(),
        ..Default::default()
    }];
    let err = reconstruct_asc_schedule_checked(&checked_input(Some("1.76"), Some("96"), &settings))
        .expect_err("an unparsable angle must be a hard error, never a silent 0.0");
    assert!(
        err.to_string().contains("P2"),
        "error must name the offending tier: {err}"
    );
}

/// An unparsable refractive index is a hard error naming the offending text, never a
/// silent `0.0`.
#[test]
fn reconstruct_asc_schedule_errors_on_an_unparsable_refractive_index() {
    let settings = [table_row("T", "0\u{b0}", "0")];
    let err =
        reconstruct_asc_schedule_checked(&checked_input(Some("garbage"), Some("96"), &settings))
            .expect_err("an unparsable refractive index must be a hard error, never a silent 0.0");
    assert!(
        err.to_string().contains("garbage"),
        "error should mention the offending text: {err}"
    );
}

/// A row with no refractive index must give a schedule the `.asc` reader takes back, with
/// the caller's stand-in index, and say that it stood in.
#[test]
fn a_checked_schedule_without_an_index_writes_and_parses_back() {
    let settings = [table_row("T", "0\u{b0}", "0, 24")];
    let found = reconstruct_asc_schedule_checked(&checked_input(None, Some("96"), &settings))
        .expect("must not error")
        .expect("one flat row");
    assert!(found.refractive_index_missing);
    assert!((found.schedule.refractive_index - 1.54).abs() < f64::EPSILON);
    assert_eq!(found.schedule.symmetry_order, 4);
    assert!(found.schedule.mirror);
    let text = asc::to_asc_string(&found.schedule).expect("writes");
    let reparsed = asc::parse_asc(&text).expect("the reader accepts what was written");
    assert!((reparsed.refractive_index - 1.54).abs() < 1e-9);
}

/// An index that is not finite or not above 1 and a gear of 0 (or beyond the reader's
/// limit) are errors, as the `.asc` reader refuses them; no `I 0` or gear 0 is ever written.
#[test]
fn the_checked_form_refuses_what_the_asc_reader_refuses() {
    let settings = [table_row("T", "0\u{b0}", "0")];
    let run = |ri: Option<&str>, gear: Option<&str>| {
        reconstruct_asc_schedule_checked(&checked_input(ri, gear, &settings))
    };
    assert!(run(Some("NaN"), Some("96")).is_err());
    assert!(run(Some("inf"), Some("96")).is_err());
    assert!(run(Some("1.0"), Some("96")).is_err());
    assert!(run(Some("0"), Some("96")).is_err());
    assert!(run(Some("1.76"), Some("0")).is_err());
    assert!(run(Some("1.76"), Some("721")).is_err());
    // A leading space is trimmed, like the angle text; a missing or unreadable gear is 96.
    let padded = run(Some(" 1.76 "), Some("junk"))
        .expect("padded index")
        .expect("a schedule");
    assert_eq!(padded.schedule.gear_teeth, 96);
    // The stand-in index is held to the same rule.
    let mut bad_fallback = checked_input(None, Some("96"), &settings);
    bad_fallback.fallback_refractive_index = 0.0;
    assert!(reconstruct_asc_schedule_checked(&bad_fallback).is_err());
}

/// A pavilion tier whose name is not digits keeps its name, so the side must come from the
/// stored sign, not from the label.
#[test]
fn a_pavilion_tier_with_a_word_for_a_name_comes_back_on_the_pavilion_side() {
    let tiers = [
        AscTier::new(-41.0, 0.0, "Main", vec![0.0, 24.0]),
        AscTier::new(35.0, 0.0, "Crown", vec![12.0]),
    ];
    let rows = angle_settings_from_tiers(&tiers);
    assert_eq!(rows[0].facet, "Main");
    assert_eq!(rows[0].angle, "-41\u{b0}");
    assert_eq!(rows[1].angle, "35\u{b0}");
    let found = reconstruct_asc_schedule_checked(&checked_input(Some("1.76"), Some("96"), &rows))
        .expect("rebuilds")
        .expect("rows");
    assert!((found.schedule.tiers[0].angle_deg - -41.0).abs() < f64::EPSILON);
    assert!((found.schedule.tiers[1].angle_deg - 35.0).abs() < f64::EPSILON);
}

/// A crown tier whose label reads as a pavilion name keeps its side: the stored angle text
/// carries an explicit plus sign that the rebuild trusts, where it would otherwise guess the
/// pavilion side from the label.
#[test]
fn a_crown_tier_with_a_pavilion_looking_name_comes_back_on_the_crown_side() {
    let tiers = [
        AscTier::new(35.0, 0.0, "PF1", vec![12.0]),
        AscTier::new(-41.0, 0.0, "PF2", vec![0.0]),
    ];
    let rows = angle_settings_from_tiers(&tiers);
    assert_eq!(rows[0].angle, "+35\u{b0}");
    assert_eq!(rows[1].angle, "-41\u{b0}");
    let found = reconstruct_asc_schedule_checked(&checked_input(Some("1.76"), Some("96"), &rows))
        .expect("rebuilds")
        .expect("rows");
    assert!((found.schedule.tiers[0].angle_deg - 35.0).abs() < f64::EPSILON);
    assert!((found.schedule.tiers[1].angle_deg - -41.0).abs() < f64::EPSILON);
}

/// A crown tier named by a digit and one named by a letter do not both become "C1".
#[test]
fn crown_tiers_named_by_a_digit_or_a_letter_get_distinct_labels() {
    let crown = |name: &str| AscTier::new(40.0, 0.0, name, vec![0.0]);
    let rows = angle_settings_from_tiers(&[crown("1"), crown("A"), crown("T")]);
    let labels: Vec<&str> = rows.iter().map(|r| r.facet.as_str()).collect();
    assert_eq!(labels, ["C1", "C2", "C3"]);
}

/// The girdle planes are written after the main ones, as a catalogue row writes them.
/// A local import stores main + girdle planes ("16+16") as a catalogue row does, which
/// the facet-count filter reads as 16 main and 16 girdle facets, not as one bare total.
#[test]
fn the_facet_count_text_separates_the_girdle_planes() {
    let tier = |angle_deg: f64, count: usize| {
        AscTier::new(
            angle_deg,
            0.0,
            "",
            (0..count)
                .map(|i| f64::from(u32::try_from(i).unwrap()))
                .collect(),
        )
    };
    assert_eq!(
        facets_count_text(&[tier(-41.0, 8), tier(35.0, 8), tier(90.0, 16)]),
        "16+16"
    );
    assert_eq!(
        crate::model::facets::parse_facets_count(Some("16+16")),
        (Some(16), Some(16))
    );
    assert_eq!(facets_count_text(&[tier(-41.0, 8), tier(0.0, 0)]), "9");
}

#[test]
fn the_asc_extension_is_stripped_whatever_its_case() {
    assert_eq!(strip_asc_extension("a.asc"), "a");
    assert_eq!(strip_asc_extension("a.ASC"), "a");
    assert_eq!(strip_asc_extension("a.Asc"), "a");
    assert_eq!(strip_asc_extension("a.psdd"), "a.psdd");
    assert_eq!(strip_asc_extension("asc"), "asc");
}
