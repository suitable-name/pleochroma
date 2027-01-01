//! Parsing a real sample file's headers/tiers, folded repeated `n <name>`
//! groups, a bare culet-like tier, wrapped continuation lines, and the
//! missing-`g`-keyword tolerance.

use super::{
    super::{
        AscLineEnding, AscParseError, parse_asc, parse_asc_with_gear_line, parse_asc_with_locations,
    },
    fixtures::real_sample,
};

#[test]
fn parses_real_sample_header_fields() {
    let Some(text) = real_sample() else {
        return;
    };
    let schedule = parse_asc(&text).expect("real sample must parse");
    assert_eq!(schedule.gemcad_version, "5.0");
    assert_eq!(schedule.gear_teeth, 96);
    assert_eq!(schedule.symmetry_order, 1);
    assert!(schedule.mirror);
    assert!((schedule.refractive_index - 1.54).abs() < 1e-9);
    assert_eq!(schedule.headers.len(), 4);
    assert_eq!(schedule.headers[0], "PC 46.019  For Fun");
    assert_eq!(schedule.footnotes.len(), 3);
}

#[test]
fn parses_real_sample_tier_count_and_fields() {
    let Some(text) = real_sample() else {
        return;
    };
    let schedule = parse_asc(&text).expect("real sample must parse");
    assert_eq!(schedule.tiers.len(), 4);

    let p1 = &schedule.tiers[0];
    assert!((p1.angle_deg - (-44.864_054)).abs() < 1e-6);
    assert!((p1.mast - 0.537_910_82).abs() < 1e-9);
    assert_eq!(p1.name, "P1");
    assert_eq!(p1.indices, vec![84.0, 12.0]);
    assert_eq!(p1.notes, "Cut to mast depth X.");
}

#[test]
fn folds_repeated_name_groups_into_one_tier() {
    // The "-90 ... 36 12 84 n G1 60 n G1 ..." row: G1's indices are split across
    // two "n G1" groups on the same physical line. All four index positions must
    // land on the single resulting tier, not be split or deduplicated away.
    let Some(text) = real_sample() else {
        return;
    };
    let schedule = parse_asc(&text).expect("real sample must parse");
    let g1 = &schedule.tiers[2];
    assert_eq!(g1.name, "G1");
    assert_eq!(g1.indices, vec![36.0, 12.0, 84.0, 60.0]);
    assert_eq!(g1.notes, "Set stone size.");
}

#[test]
fn single_index_culet_like_tier_parses() {
    let Some(text) = real_sample() else {
        return;
    };
    let schedule = parse_asc(&text).expect("real sample must parse");
    let u = &schedule.tiers[3];
    assert!((u.angle_deg - 0.0).abs() < 1e-9);
    assert_eq!(u.name, "U");
    assert_eq!(u.indices, vec![96.0]);
    assert_eq!(u.notes, "");
}

#[test]
fn handles_continuation_lines_for_wrapped_index_lists() {
    // Verified real wrap pattern: a bare-number continuation line, then the next
    // record starts fresh on its own "a" line.
    let content = "GemCad 5.0\n\
                    g 96 0.0\n\
                    y 1 n\n\
                    I 1.72\n\
                    H Test\n\
                    a 90.000000 1.08976142 96 n G1 91 85 80 75 69 64 59 53 48 43 37 32 27 21 16\n\
                     11 5 G Or continuous girdle\n\
                    a -44.001549 0.51438487 96 n P1 85 75 64 53 43 32 21 11 G Cut to TCP\n";
    let schedule = parse_asc(content).expect("must parse continuation lines");
    assert_eq!(schedule.tiers.len(), 2);
    let g1 = &schedule.tiers[0];
    // 96 (gear ref) + 91..16 (15 more on the first line) + 11, 5 (continuation) = 18.
    assert_eq!(
        g1.indices.len(),
        18,
        "wrapped continuation indices must be folded into the same tier"
    );
    assert_eq!(g1.notes, "Or continuous girdle");
}

#[test]
fn handles_n_name_continuation_line() {
    let content = "GemCad 5.0\n\
                    g 96 0.0\n\
                    y 1 n\n\
                    I 1.72\n\
                    H Test\n\
                    a -53.00 0.83825 93 87 81 75 69 63 57 51 45 39 33 27 21 15 9 3\n\
                     n 4\n\
                    a -48.00 0.82316 0 n 3 90 84 78 72 66 60 54 48 42 36 30 24 18 12 6\n";
    let schedule = parse_asc(content).expect("must parse 'n <name>' continuation");
    assert_eq!(schedule.tiers.len(), 2);
    assert_eq!(schedule.tiers[0].name, "4");
    assert_eq!(schedule.tiers[0].indices.len(), 16);
}

#[test]
fn tolerates_missing_g_keyword_prefix() {
    // Real corpus file ("Astryx Star") whose gear line lacks the leading "g".
    let content = "GemCad 5.0\n\
                    96 0.0\n\
                    y 8 n\n\
                    I 1.54\n\
                    H Astryx Star\n\
                    a -42.800507 0.53960274 92 n P1 84 76 68 60 52 44 36 28 20 12 4 G Cut to centerpoint.\n";
    let schedule = parse_asc(content).expect("must tolerate a bare gear line");
    assert_eq!(schedule.gear_teeth, 96);
}

#[test]
fn the_gear_line_is_the_line_the_reader_kept() {
    let tiers = "I 1.54\na 0 0.32 n Table\n";
    // A plain, a glued and a bare gear line, each on line 2.
    for gear in ["g 96 0.0", "g96 0.0", "96 0.0"] {
        let text = format!("GemCad 5.0\n{gear}\ny 4 y\n{tiers}");
        let (schedule, line) = parse_asc_with_gear_line(&text).expect("parses");
        assert_eq!(schedule.gear_teeth, 96, "{gear}");
        assert_eq!(line, Some(2), "{gear}");
    }
    // The last gear record wins, a comment is not one, and the byte-order mark shifts nothing.
    let text = "\u{feff}; g 12 0\nGemCad 5.0\ng96 0.0\ny 4 y\ng 80 0\n".to_owned() + tiers;
    let (schedule, line) = parse_asc_with_gear_line(&text).expect("parses");
    assert_eq!(schedule.gear_teeth, 80);
    assert_eq!(line, Some(5));
    // A word that only starts like a glued gear (`g2a`) is not a gear record: here it follows
    // a tier and is ignored free text, so the gear line stays where the reader found it.
    let text = format!("GemCad 5.0\ng 96 0.0\ny 4 y\n{tiers}g2a 24 48\n");
    let (_, line) = parse_asc_with_gear_line(&text).expect("parses");
    assert_eq!(line, Some(2));
}

/// A Unicode minus (U+2212) reads as `-` in the header fields too, so a glued `g\u{2212}96`
/// (split with a warning) re-parses the same as the spaced form.
#[test]
fn the_gear_line_accepts_a_unicode_minus() {
    let spaced = "GemCad 5.0\ng \u{2212}96 0.0\ny 8 y\nI 1.54\na 41 0.5 0\n";
    let schedule = parse_asc(spaced).expect("a Unicode minus gear parses");
    assert_eq!(schedule.gear_teeth, -96);
    assert_eq!(schedule.warnings, Vec::<String>::new());

    let glued = "GemCad 5.0\ng\u{2212}96 0.0\ny 8 y\nI 1.54\na 41 0.5 0\n";
    let schedule = parse_asc(glued).expect("a glued Unicode minus gear parses");
    assert_eq!(schedule.gear_teeth, -96);
    assert_eq!(schedule.warnings.len(), 1, "{:?}", schedule.warnings);

    let angle = "GemCad 5.0\ng 96 \u{2212}0.5\ny 8 y\nI 1.54\na 41 0.5 0\n";
    let schedule = parse_asc(angle).expect("a Unicode minus index offset parses");
    assert_eq!(schedule.gear_index_offset, -0.5);
}

#[test]
fn a_text_without_a_gear_line_is_still_refused() {
    let text = "GemCad 5.0\ny 4 y\nI 1.54\na 0 0.32 n Table\n";
    assert!(parse_asc_with_gear_line(text).is_err());
}

#[test]
fn locations_follow_the_records_the_reader_kept() {
    // The lone 'a' on line 10 names the wrapped tier. The final tier ends at EOF.
    let text = concat!(
        "\u{feff}; g 12 0\r\n",
        "GemCad 5.0\r\n",
        "g 96 0\r\n",
        "y 4 y\r\n",
        "I 1.54\r\n",
        "\r\n",
        "a -42 0.6 0\r\n",
        "  24 n\r\n",
        "; comment within the wrapped tier\r\n",
        "  a\r\n",
        "  48\r\n",
        "g 80 0.25\r\n",
        "# a 0 0.9 0\r\n",
        "a 31 0.4 12 n Crown\r\n",
        "a 0 0.2 n Table",
    );

    let (schedule, locations) = parse_asc_with_locations(text).expect("parses with locations");
    assert_eq!(locations.gear_line, Some(12));
    assert_eq!(locations.tier_lines, [7, 14, 15]);
    assert_eq!(schedule.line_ending, AscLineEnding::CrLf);
    assert_eq!(schedule.gear_teeth, 80);
    assert_eq!(schedule.warnings.len(), 1);
    assert_eq!(schedule.tiers.len(), 3);
    assert_eq!(schedule.tiers[0].name, "a");
    assert_eq!(schedule.tiers[0].indices, [0.0, 24.0, 48.0]);
    assert_eq!(schedule.tiers[1].name, "Crown");
    assert_eq!(schedule.tiers[2].name, "Table");

    let (gear_schedule, gear_line) = parse_asc_with_gear_line(text).expect("parses");
    assert_eq!(gear_line, locations.gear_line);
    assert_eq!(gear_schedule, schedule);
    assert_eq!(parse_asc(text).expect("parses without locations"), schedule);
}

#[test]
fn locations_preserve_the_original_tier_error() {
    let text = "GemCad 5.0\ng 96 0\ny 4 y\nI 1.54\na 31 0.4 12\n# last tier follows\na 0 bad";
    let expected = AscParseError::MastNotNumeric {
        line: 7,
        token: "bad".to_owned(),
    };

    assert_eq!(
        parse_asc_with_locations(text).expect_err("invalid mast must fail"),
        expected
    );
    assert_eq!(
        parse_asc_with_gear_line(text).expect_err("invalid mast must fail"),
        expected
    );
    assert_eq!(
        parse_asc(text).expect_err("invalid mast must fail"),
        expected
    );
}
