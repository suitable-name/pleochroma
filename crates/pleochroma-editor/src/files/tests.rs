use std::error::Error;

use pleochroma_formats::asc::parse_asc;

use super::*;

/// Pins the two refusals of a file that several programs say.
#[test]
fn a_refused_file_is_called_a_design() {
    assert_eq!(
        write_refusal(".asc", &"header #0 is bad"),
        "Cannot write this design as .asc: header #0 is bad"
    );
    assert_eq!(
        write_refusal(".gcs", &"no tiers"),
        "Cannot write this design as .gcs: no tiers"
    );
    assert_eq!(
        converted_refusal(&"line 3"),
        "the converted design does not parse: line 3"
    );
}

#[test]
fn kinds_are_read_from_the_extension_case_insensitively() {
    assert_eq!(
        InputFileKind::from_file_name("a.ASC"),
        Some(InputFileKind::Asc)
    );
    assert_eq!(
        InputFileKind::from_file_name("x.Gem"),
        Some(InputFileKind::Gem)
    );
    assert_eq!(
        InputFileKind::from_file_name("x.gcs"),
        Some(InputFileKind::Gcs)
    );
    assert_eq!(
        InputFileKind::from_file_name("sky.HDR"),
        Some(InputFileKind::Hdr)
    );
    assert_eq!(InputFileKind::from_file_name("notes.pdf"), None);
    assert_eq!(InputFileKind::from_file_name("no_extension"), None);
    assert!(!InputFileKind::Hdr.is_design());
    assert!(InputFileKind::Gcs.is_design());
    assert!(InputFileKind::Design.is_design());
}

/// The `.psdd` extension is a design file, in any case; other `.toml` names are not.
#[test]
fn psdd_is_the_design_file_extension() {
    for name in ["round.psdd", "ROUND.PSDD"] {
        assert_eq!(
            InputFileKind::from_file_name(name),
            Some(InputFileKind::Design),
            "{name}"
        );
    }
    assert_eq!(InputFileKind::from_file_name("settings.toml"), None);
}

const DESIGN_HEADER: &str = "format = \"pleochroma-design\"\nversion = 1\n";

#[test]
fn names_alone_decide_the_binary_and_text_kinds() {
    let kind = |name: &str| InputFileKind::classify(name, b"");
    assert_eq!(kind("sky.HDR"), Some(InputFileKind::Hdr));
    assert_eq!(kind("round.asc"), Some(InputFileKind::Asc));
    assert_eq!(kind("round.gem"), Some(InputFileKind::Gem));
    assert_eq!(kind("round.GCS"), Some(InputFileKind::Gcs));
    assert_eq!(kind("notes.txt"), None);
    assert_eq!(kind("noextension"), None);
}

#[test]
fn a_design_file_is_a_design_under_its_extension_in_any_case() {
    let bytes = DESIGN_HEADER.as_bytes();
    for name in [
        "round.psdd",
        "ROUND.PSDD",
        // A design body under a `.toml` name is still read as one.
        "round.toml",
    ] {
        assert_eq!(
            InputFileKind::classify(name, bytes),
            Some(InputFileKind::Design),
            "{name}"
        );
    }
}

#[test]
fn an_unrecognised_header_falls_back_to_the_extension() {
    let kind = InputFileKind::classify;
    assert_eq!(kind("a.psdd", b"x = 1\n"), Some(InputFileKind::Design));
    assert_eq!(kind("a.toml", b"x = 1\n"), None);
    assert_eq!(
        kind("a.psdd", &[0xff, 0xfe, 0x00]),
        Some(InputFileKind::Design)
    );
    assert_eq!(kind("a.toml", &[0xff, 0xfe, 0x00]), None);
}

#[test]
fn a_byte_order_mark_does_not_hide_the_header() {
    let mut bytes = vec![0xef, 0xbb, 0xbf];
    bytes.extend_from_slice(DESIGN_HEADER.as_bytes());
    assert_eq!(
        InputFileKind::classify("a.toml", &bytes),
        Some(InputFileKind::Design)
    );
}

#[test]
fn converted_names_take_the_stem_on_every_platform() {
    for (name, expected) in [
        ("Round Brilliant.gem", "Round Brilliant.asc"),
        (r"dir\Round.gem", "Round.asc"),
        (r"dir\inner/Éclat.gcs", "Éclat.asc"),
        ("a.b.gcs", "a.b.asc"),
        ("noext", "noext.asc"),
        (".gcs", "design.asc"),
        ("", "design.asc"),
        ("dir/", "design.asc"),
    ] {
        assert_eq!(converted_asc_file_name(name), expected, "{name}");
    }
}

#[test]
fn the_first_non_blank_header_names_the_file() {
    let headers = [String::new(), "My Oval".to_owned()];
    assert_eq!(suggested_asc_file_name(None, &headers), "My Oval.asc");
    assert_eq!(
        suggested_asc_file_name(Some("recorded.ASC"), &headers),
        "recorded.ASC"
    );
    let headers = [" \t".to_owned(), "My: Oval?".to_owned(), "Last".to_owned()];
    assert_eq!(suggested_asc_file_name(None, &headers), "My_ Oval_.asc");
    assert_eq!(
        suggested_asc_file_name(None, &headers[..1]),
        "edited_design.asc"
    );
}

fn lines(list: &[&str]) -> Vec<String> {
    list.iter().map(|line| (*line).to_owned()).collect()
}

const REBUILT: &str = "RECONSTRUCTED -- mast distances are solved, not original -- x";
const OPEN_SOLID: &str = "NOT A CLOSED SOLID -- x";

#[test]
fn splitting_and_joining_the_title_changes_nothing() {
    let cases: [&[&str]; 8] = [
        &[],
        &["T"],
        &["T", "x"],
        &["", "x"],
        &[REBUILT],
        &[REBUILT, "T"],
        &[OPEN_SOLID, REBUILT, "T", "x"],
        &[REBUILT, "", "x"],
    ];
    for case in cases {
        let headers = lines(case);
        let (title, other) = split_title(&headers);
        assert_eq!(join_title(&title, other), headers, "{case:?}");
    }
    assert_eq!(
        split_title(&lines(&[REBUILT, "T", "x"])),
        ("T".to_owned(), lines(&[REBUILT, "x"]))
    );
}

#[test]
fn a_changed_title_keeps_the_marker_in_front() {
    let join = |title: &str, other: &[&str]| join_title(title, lines(other));
    assert_eq!(join("New", &[REBUILT, "x"]), lines(&[REBUILT, "New", "x"]));
    assert_eq!(join("", &[REBUILT]), lines(&[REBUILT]));
    assert_eq!(join("", &["x"]), lines(&["", "x"]));
    assert_eq!(join("", &[]), lines(&[]));
    assert_eq!(join("T", &["x", REBUILT]), lines(&["T", "x", REBUILT]));
    let (title, other) = split_title(&lines(&["T", REBUILT, "x"]));
    assert_eq!(join_title(&title, other), lines(&[REBUILT, "T", "x"]));
}

#[test]
fn a_file_name_skips_markers_and_blank_lines() {
    let named = |recorded, headers: &[&str]| suggested_asc_file_name(recorded, &lines(headers));
    assert_eq!(named(None, &[REBUILT, "My Oval"]), "My Oval.asc");
    assert_eq!(named(None, &[REBUILT, "", "My Oval"]), "My Oval.asc");
    assert_eq!(named(None, &[REBUILT]), "edited_design.asc");
    assert_eq!(named(Some("kept.asc"), &[REBUILT]), "kept.asc");
}

#[test]
fn file_names_are_safe_on_every_platform() {
    assert_eq!(
        cutting_sheet_file_name("STONE.ASC"),
        "STONE_cutting_sheet.html"
    );
    assert_eq!(cutting_sheet_pdf_file_name("É.AsC"), "É_cutting_sheet.pdf");
    assert_eq!(diagram_file_name("a.asc.asc"), "a.asc_diagram.png");
    assert_eq!(diagram_file_name("a"), "a_diagram.png");
    assert_eq!(diagram_file_name("éasc"), "éasc_diagram.png");
    assert_eq!(diagram_file_name("💎.AsC"), "💎_diagram.png");

    for (input, expected) in [
        ("a\tb", "a_b"),
        ("a\0b\nc\u{7f}d", "a_b_c_d"),
        (r#"\/:*?"<>|"#, "_________"),
        ("CON", "_CON"),
        ("nul.txt", "_nul.txt"),
        ("PrN.foo.asc", "_PrN.foo.asc"),
        ("aUx", "_aUx"),
        ("CoM1.gem", "_CoM1.gem"),
        ("lPt9.asc", "_lPt9.asc"),
        ("COM\u{b9}", "_COM\u{b9}"),
        ("conin$", "_conin$"),
        ("COM0", "COM0"),
        ("LPT10", "LPT10"),
        ("console", "console"),
        ("x.nul", "x.nul"),
        (" Oval. ", "Oval"),
        ("... .", "design"),
        ("  翠玉 🌙  ", "翠玉 🌙"),
    ] {
        assert_eq!(sanitize_file_name(input), expected, "{input:?}");
    }
    for glyph in ["x", "é"] {
        let stem = sanitize_file_name(&glyph.repeat(300));
        assert_eq!(stem.chars().count(), 120);
        assert_eq!(stem, glyph.repeat(120));
    }
    let long_device = sanitize_file_name(&format!("COM9.{}", "é".repeat(300)));
    assert_eq!(long_device, format!("_COM9.{}", "é".repeat(114)));
    let device = format!("lpt1.{}", "é".repeat(113));
    assert_eq!(
        sanitize_file_name(&format!("{device}.x")),
        format!("_{device}")
    );
    assert_eq!(
        sanitize_file_name(&format!("{device}\tx")),
        format!("_{device}_")
    );
    let prefix = "x".repeat(119);
    assert_eq!(sanitize_file_name(&format!("{prefix}.x")), prefix);
    assert_eq!(sanitize_file_name(&format!("{prefix} x")), prefix);
}

#[test]
fn a_taken_name_is_numbered_after_it_is_made_safe() {
    let taken = ["a_b.asc", "a_b (2).asc"];
    let is_taken = |name: &str| taken.contains(&name);
    assert_eq!(unused_file_name("a:b", "asc", is_taken), "a_b (3).asc");
    assert_eq!(unused_file_name("Oval", "asc", is_taken), "Oval.asc");
    assert_eq!(unused_file_name("Oval.", "", |_| false), "Oval");
    // The stem gives way to the number, on a character boundary.
    let long = format!("{}.gcs", "é".repeat(120));
    assert_eq!(
        unused_file_name(&"é".repeat(300), "gcs", |name| name == long),
        format!("{} (2).gcs", "é".repeat(116))
    );
    assert_eq!(unused_file_name("x", "asc", |_| true), "x.asc");
}

#[test]
fn the_closure_marker_follows_the_current_problem() {
    let headers = ["Oval".to_owned()];
    let stamped = headers_with_closure_marker(&headers, Some("Unbounded"));
    assert_eq!(stamped, ["NOT A CLOSED SOLID -- Unbounded", "Oval"]);
    assert_eq!(headers, ["Oval"]);
    let refreshed = headers_with_closure_marker(&stamped, Some("Degenerate"));
    assert_eq!(refreshed, ["NOT A CLOSED SOLID -- Degenerate", "Oval"]);
    assert_eq!(headers_with_closure_marker(&refreshed, None), headers);
    assert_eq!(
        headers_with_closure_marker(&refreshed, Some("Degenerate")),
        refreshed
    );

    let several = [
        "NOT A CLOSED SOLID",
        "NOT A CLOSED SOLID -- old",
        "NOT A CLOSED SOLID -- stale",
        "NOT A CLOSED SOLID discussion",
        "NOT A CLOSED SOLIDITY",
        "NOT A CLOSED SOLID -- interior",
        "Oval",
    ]
    .map(str::to_owned);
    assert_eq!(headers_with_closure_marker(&several, None), several[3..]);
    let current = headers_with_closure_marker(&several, Some("Open"));
    assert_eq!(current[0], "NOT A CLOSED SOLID -- Open");
    assert_eq!(current[1..], several[3..]);
    assert_eq!(headers_with_closure_marker(&[], None), [] as [String; 0]);
    assert_eq!(headers_with_closure_marker(&[], Some("Open")), current[..1]);
}

#[test]
fn a_corrupt_gem_is_a_typed_error_and_asc_is_refused() {
    let err = convert_foreign_design("x.gem", InputFileKind::Gem, &[1, 2, 3])
        .expect_err("three bytes are no .gem");
    assert!(err.starts_with("not a readable .gem file"), "{err}");
    assert!(convert_foreign_design("x.asc", InputFileKind::Asc, b"GemCad 5.0\n").is_err());
}

#[test]
fn editor_save_names_use_the_recorded_name_or_the_header() {
    assert_eq!(suggested_asc_file_name(Some("mine.asc"), &[]), "mine.asc");
    assert_eq!(
        suggested_asc_file_name(None, &["My: Oval?".to_string()]),
        "My_ Oval_.asc"
    );
    assert_eq!(
        suggested_asc_file_name(None, &["   ".to_string()]),
        "edited_design.asc"
    );
    assert_eq!(suggested_asc_file_name(None, &[]), "edited_design.asc");
    assert_eq!(
        cutting_sheet_file_name("round.asc"),
        "round_cutting_sheet.html"
    );
    assert_eq!(
        cutting_sheet_pdf_file_name("round.asc"),
        "round_cutting_sheet.pdf"
    );
    assert_eq!(diagram_file_name("round.asc"), "round_diagram.png");
    assert_eq!(sanitize_file_name(" <> "), "__");
    assert_eq!(sanitize_file_name("   "), "design");
}

#[test]
fn a_non_foreign_kind_is_refused_by_name() {
    let error = convert_foreign_design("x.asc", InputFileKind::Asc, b"GemCad 5.0\n")
        .expect_err("an ASC file needs no conversion");
    assert_eq!(error, "'x.asc' is not a .gem or .gcs design");
}

#[test]
fn a_gcs_converts_to_asc_with_one_line_fields() {
    let bytes = br#"<GemCutStudio version="1000">
        <index gear="96" symmetry="1"/>
        <tier angle="45" depth="0.6" name="Top&#13;&#10;&#10;Row"
              instructions="Cut&#10;&#13;slowly" frosting="0.5">
            <facet index_angle="90"/>
        </tier>
        <render refractive_index="1.6"/>
        <info title="River&#13;&#10;Stone" footer1="Check&#10;&#10;twice"/>
    </GemCutStudio>"#;
    let design = convert_foreign_design("dir/River.gcs", InputFileKind::Gcs, bytes)
        .expect("one tier with a frosted facet");
    assert_eq!(design.asc_file_name, "River.asc");
    assert_eq!(design.frosting, [(0, GcsTierFrosting::Whole)]);
    let schedule = parse_asc(&design.asc_text).expect("converted GCS is readable ASC");
    assert_eq!(schedule.headers, ["River Stone"]);
    assert_eq!(schedule.footnotes, ["Check twice"]);
    assert_eq!(schedule.tiers.len(), 1);
    let tier = &schedule.tiers[0];
    assert_eq!(tier.indices, [24.0]);
    assert_eq!(tier.name(), "Top_Row");
    assert_eq!(tier.notes, "Cut slowly");
}

#[test]
fn gcs_warnings_and_frosted_slots_keep_their_order() {
    let bytes = br#"<GemCutStudio version="1000">
        <index gear="96"/>
        <unhandled/>
        <second_unknown/>
        <tier angle="35" depth="0.7" visible="false">
            <facet index_angle="60"/>
        </tier>
        <tier angle="40" depth="0.6">
            <facet index_angle="90"/>
            <facet index_angle="180" frosting="0.5"/>
        </tier>
    </GemCutStudio>"#;
    let source = parse_gcs_bytes(bytes).expect("readable GCS with warnings");
    let expected = gcs_to_asc_schedule(&source).warnings;
    assert!(source.warnings.len() >= 2);
    assert!(expected.len() > source.warnings.len());
    let design = convert_foreign_design("x.gcs", InputFileKind::Gcs, bytes)
        .expect("warnings do not prevent conversion");
    assert_eq!(design.warnings, expected);
    assert!(design.warnings.starts_with(&source.warnings));
    assert_eq!(design.frosting, [(1, GcsTierFrosting::Facets(vec![1]))]);
    let schedule = parse_asc(&design.asc_text).expect("two readable tiers");
    assert_eq!(schedule.tiers.len(), 2);
    assert_eq!(schedule.tiers[1].indices, [24.0, 48.0]);
}

#[test]
fn a_design_with_no_facets_is_refused() {
    let bytes = br#"<GemCutStudio version="1000"><index gear="96"/></GemCutStudio>"#;
    let error = convert("empty.gcs", InputFileKind::Gcs, bytes).expect_err("no tiers");
    assert!(matches!(error, ConversionError::NoFacets(".gcs")));
    assert!(error.source().is_none());
    assert_eq!(
        convert_foreign_design("empty.gcs", InputFileKind::Gcs, bytes),
        Err("the .gcs file describes no facets".to_owned())
    );

    let mut empty = Vec::new();
    append_gem_trailer(&mut empty, 1.6);
    assert_eq!(
        convert_foreign_design("empty.gem", InputFileKind::Gem, &empty),
        Err("the .gem file describes no facets".to_owned())
    );
}

fn push_gem_string(bytes: &mut Vec<u8>, value: &[u8]) {
    bytes.push(u8::try_from(value.len()).expect("short fixture string"));
    bytes.extend_from_slice(value);
}

// An original one-facet GEM record. Its plane is x + z = 1. Strings are
// Windows-1252 with a byte count, including the tab between label and notes.
fn one_facet_gem(refractive_index: f64) -> Vec<u8> {
    let mut bytes = Vec::new();
    for component in [1.0_f64, 0.0, 1.0] {
        bytes.extend(component.to_le_bytes());
    }
    bytes.extend(1_i32.to_le_bytes()); // Tier number.
    push_gem_string(&mut bytes, b"Side\r\n\nA\tMeet\r\nat edge");
    bytes.extend(0_i32.to_le_bytes()); // End of vertices.
    append_gem_trailer(&mut bytes, refractive_index);
    bytes
}

fn append_gem_trailer(bytes: &mut Vec<u8>, refractive_index: f64) {
    bytes.extend((-99_999.0_f64).to_le_bytes());
    for value in [1_i32, 0, 96] {
        bytes.extend(value.to_le_bytes()); // Symmetry, mirror and gear.
    }
    bytes.extend(refractive_index.to_le_bytes());
    bytes.extend(0x7fff_u32.to_le_bytes());
    bytes.extend(0.0_f64.to_le_bytes()); // Gear offset.
    push_gem_string(bytes, b"Caf\xe9\nStone");
    bytes.extend([0; 3]); // Remaining headings.
    push_gem_string(bytes, b"Use\rloupe");
    bytes.extend([0; 3]); // Remaining footnotes.
}

#[test]
fn a_gem_round_trips_its_facet_and_text_and_reports_the_preform() {
    let mut bytes = one_facet_gem(1.6);
    bytes.extend_from_slice(b"\x07preform");
    bytes.extend(one_facet_gem(1.6));
    let design = convert_foreign_design(r"dir\Side.gem", InputFileKind::Gem, &bytes)
        .expect("one GEM facet and an optional preform");
    assert_eq!(design.asc_file_name, "Side.asc");
    assert_eq!(design.frosting, [] as [(usize, GcsTierFrosting); 0]);
    let source = parse_gem(&bytes).expect("well-framed GEM");
    assert_ne!(design.warnings, [] as [String; 0]);
    assert_eq!(design.warnings, gem_to_asc_schedule(&source).warnings);

    let schedule = parse_asc(&design.asc_text).expect("converted GEM is readable ASC");
    assert_eq!(schedule.headers, ["Café Stone"]);
    assert_eq!(schedule.footnotes, ["Use loupe"]);
    assert_eq!(schedule.tiers.len(), 1);
    let tier = &schedule.tiers[0];
    assert_eq!(tier.indices, [24.0]);
    assert_eq!(tier.name(), "Side_A");
    assert_eq!(tier.notes, "Meet at edge");
}

#[test]
fn each_free_text_field_collapses_runs_without_changing_other_spaces() {
    // The readers can already flatten some fields. Exercise the editor's pass
    // directly as well, so those normalizations cannot mask a missed field.
    let mut schedule = gem_to_asc_schedule(&parse_gem(&one_facet_gem(1.6)).expect("fixture"));
    schedule.headers = vec!["Top\r\n\rLine".to_owned(), "By\nName".to_owned()];
    schedule.footnotes = vec!["Bottom\n\nLine".to_owned()];
    schedule.tiers[0].notes = "Meet\rhere  first".to_owned();
    flatten_line_breaks(&mut schedule);
    assert_eq!(schedule.headers, ["Top Line", "By Name"]);
    assert_eq!(schedule.footnotes, ["Bottom Line"]);
    assert_eq!(schedule.tiers[0].notes, "Meet here  first");
}

#[test]
fn parse_errors_retain_the_reader_and_its_reason() {
    let gem = convert("x.gem", InputFileKind::Gem, &[1, 2, 3]).expect_err("truncated GEM");
    assert!(matches!(gem, ConversionError::Gem(_)));
    assert!(
        gem.source()
            .is_some_and(<dyn std::error::Error>::is::<GemParseError>)
    );

    let bytes = b"<broken>";
    let gcs = convert("x.gcs", InputFileKind::Gcs, bytes).expect_err("missing GCS root");
    assert!(matches!(gcs, ConversionError::Gcs(_)));
    let reason = gcs.source().expect("GCS parser error");
    assert!(reason.is::<GcsParseError>());
    assert_eq!(
        convert_foreign_design("x.gcs", InputFileKind::Gcs, bytes),
        Err(format!("not a readable .gcs file: {reason}"))
    );
}

#[test]
fn a_gem_number_outside_the_asc_range_is_replaced_and_reported() {
    // GEM accepts this finite refractive index. ASC has a 1e6 magnitude limit, so the
    // reader substitutes its default before the writer sees the number.
    let bytes = one_facet_gem(1_000_001.0);
    let design = convert_foreign_design("x.gem", InputFileKind::Gem, &bytes)
        .expect("the out-of-range index is replaced");
    assert_eq!(
        design.warnings,
        ["the .gem file states a refractive index of 1.000001e6, beyond 1e6; 1.54 assumed"]
    );
    let schedule = parse_asc(&design.asc_text).expect("converted GEM is readable ASC");
    assert_eq!(schedule.refractive_index.to_bits(), 1.54_f64.to_bits());
}

#[test]
fn a_writer_refusal_reports_the_writer() {
    // The readers repair what the writer would refuse, so no file leads here: the error is
    // built from a schedule the writer does refuse.
    let refusal = to_asc_string(&AscSchedule::default()).expect_err("no gear, no index");
    let error = ConversionError::Write(refusal);
    let reason = error.source().expect("ASC writer error");
    assert!(reason.is::<AscWriteError>());
    assert_eq!(
        error.to_string(),
        format!("its cutting instructions cannot be written as .asc: {reason}")
    );
}
