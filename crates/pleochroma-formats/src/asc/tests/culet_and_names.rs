//! The culet/table side convention, per-index facet names, glued keywords and the
//! other lenient-read fixes to the `.asc` reader.

use super::{
    super::{AscSchedule, AscTier, parse_asc, to_asc_string, write::to_asc_string_observed},
    fixtures::TWO_NAMES_TIER_LINE,
};

const HDR: &str = "GemCad 5.0\ng 96 0.0\ny 1 n\nI 1.54\n";

fn parse_with(tiers: &str) -> AscSchedule {
    parse_asc(&format!("{HDR}{tiers}")).expect("fixture must parse")
}

/// The `a ...` lines of `to_asc_string(schedule)`.
fn written_tier_lines(schedule: &AscSchedule) -> Vec<String> {
    to_asc_string(schedule)
        .expect("must write")
        .lines()
        .filter(|line| line.starts_with("a "))
        .map(str::to_string)
        .collect()
}

/// The three real corpus culet spellings (pc45015 tier 4, pc43001a tier 3,
/// pc45116): a zero angle with a negative distance becomes a sign-negative zero
/// angle with a positive mast, whatever tier came before it.
#[test]
fn corpus_culet_lines_become_sign_negative_zero_with_positive_mast() {
    let schedule = parse_with(
        "a 41 0.5 0 48\n\
         a 0.00 -0.28924 0\n\
         a 0.00 -0.368 0\n\
         a -0.000000 -0.76837424 96 n F G SMALL CULET FACET\n",
    );
    let expected_masts = [0.28924, 0.368, 0.768_374_24];
    for (tier, mast) in schedule.tiers[1..].iter().zip(expected_masts) {
        assert_eq!(tier.angle_deg, 0.0);
        assert!(tier.angle_deg.is_sign_negative(), "{tier:?}");
        assert!(tier.is_culet());
        assert_eq!(tier.mast, mast);
    }
    assert_eq!(schedule.tiers[3].name, "F");
    assert_eq!(schedule.tiers[3].notes, "SMALL CULET FACET");
    assert_eq!(schedule.warnings, Vec::<String>::new());
}

/// pc28212's `a 0.000000 0.57655827 96 n T` straight after a pavilion tier is the
/// table: a positive zero, not a culet.
#[test]
fn positive_zero_after_a_pavilion_tier_is_the_table() {
    let schedule = parse_with("a -41 0.6 0 48\na 0.000000 0.57655827 96 n T\n");
    let table = &schedule.tiers[1];
    assert_eq!(table.angle_deg, 0.0);
    assert!(!table.angle_deg.is_sign_negative());
    assert!(!table.is_culet());
    assert_eq!(table.mast, 0.576_558_27);
}

/// A negative distance on a nonzero angle is undocumented: its magnitude is stored,
/// with a warning.
#[test]
fn negative_mast_on_a_nonzero_angle_is_stored_as_its_magnitude_and_warns() {
    let schedule = parse_with("a -41 -0.6 0\n");
    assert_eq!(schedule.tiers[0].angle_deg, -41.0);
    assert_eq!(schedule.tiers[0].mast, 0.6);
    assert_eq!(schedule.warnings.len(), 1);
    assert!(schedule.warnings[0].contains("negative mast"));
}

/// A signed-zero distance counts as negative: `a 0 -0 0` is a culet, and on a nonzero
/// angle `-0` is just a zero distance, with no warning.
#[test]
fn a_negative_zero_mast_is_a_culet_on_a_zero_angle() {
    assert!(parse_with("a 0 -0 0\n").tiers[0].is_culet());
    let schedule = parse_with("a -41 -0 0\n");
    assert_eq!(schedule.tiers[0].angle_deg, -41.0);
    assert!(!schedule.tiers[0].mast.is_sign_negative());
    assert_eq!(schedule.warnings, Vec::<String>::new());
}

/// A tier built by hand as a table with a negative mast is written with the mast's
/// magnitude: `a 0 -0.5` would read back as a culet.
#[test]
fn a_table_with_a_negative_mast_is_not_written_as_a_culet() {
    let schedule = AscSchedule {
        gemcad_version: "5.0".to_string(),
        gear_teeth: 96,
        symmetry_order: 1,
        refractive_index: 1.54,
        tiers: vec![AscTier {
            angle_deg: 0.0,
            mast: -0.5,
            indices: vec![96.0],
            ..AscTier::default()
        }],
        ..AscSchedule::default()
    };
    assert_eq!(
        written_tier_lines(&schedule),
        vec!["a 0 0.5 96".to_string()]
    );
    let reparsed = parse_asc(&to_asc_string(&schedule).expect("must write")).expect("reparse");
    assert!(!reparsed.tiers[0].is_culet());
}

/// A tier renamed through `name` alone is written under the new name, not under the
/// names `index_names` still holds.
#[test]
fn a_renamed_tier_is_written_under_its_new_name() {
    let mut schedule = parse_with("a -41 0.6 3 n P1 9 15\n");
    schedule.tiers[0].name = "Pavilion".to_string();
    assert_eq!(
        written_tier_lines(&schedule),
        vec!["a -41 0.6 3 n Pavilion 9 15".to_string()]
    );
}

/// A name-less tier's automatic label skips a label another tier really carries.
#[test]
fn an_automatic_label_never_repeats_a_real_name() {
    let mut schedule = parse_with("a 41 0.5 3 n x\na 30 0.6 3 n C1\n");
    schedule.tiers[0].name = String::new();
    schedule.tiers[0].index_names = vec![(0, " ".to_string())];
    let lines = written_tier_lines(&schedule);
    assert_eq!(lines[0], "a 41 0.5 3 n C2");
    assert_eq!(lines[1], "a 30 0.6 3 n C1");
}

/// A whitespace-only note is not written as an empty `G` field.
#[test]
fn a_whitespace_only_note_is_not_written() {
    let mut schedule = parse_with("a 41 0.5 3\n");
    schedule.tiers[0].notes = "   ".to_string();
    assert_eq!(
        written_tier_lines(&schedule),
        vec!["a 41 0.5 3".to_string()]
    );
}

/// A tier with thousands of named indices writes every name after its
/// own index, reading each name entry once. Every third index has no name and every seventh
/// named one carries its name twice. Fails when the writer searches the name list for each
/// index (`entries * indices` reads), or places any name elsewhere.
#[test]
fn many_named_indices_each_keep_their_name_at_their_own_index() {
    for count in [1500_usize, 3000] {
        let mut names = Vec::new();
        let mut folded = Vec::new();
        let mut indices = Vec::new();
        let mut expected = vec!["a".to_string(), "41".to_string(), "0.5".to_string()];
        for i in 0..count {
            let tooth = u32::try_from(i % 96).expect("below 96") + 1;
            indices.push(f64::from(tooth));
            expected.push(tooth.to_string());
            if i % 3 == 2 {
                continue;
            }
            folded.push(format!("N{i}"));
            let times = if i % 7 == 0 { 2 } else { 1 };
            for _ in 0..times {
                names.push((i, format!("N{i}")));
                expected.extend(["n".to_string(), format!("N{i}")]);
            }
        }
        let mut schedule = parse_with("a 41 0.5 0\n");
        let tier = &mut schedule.tiers[0];
        tier.indices.clone_from(&indices);
        tier.set_name(folded.join("/"));
        tier.set_index_names(names.clone()).expect("in index order");

        let mut visits = 0_usize;
        let text = to_asc_string_observed(&schedule, &mut || visits += 1).expect("writes");
        assert!(
            visits >= names.len() && visits <= names.len() + indices.len(),
            "{visits} reads for {} names at {count} indices",
            names.len()
        );
        let line = text
            .lines()
            .find(|line| line.starts_with("a "))
            .expect("the tier line");
        assert_eq!(line.split_whitespace().collect::<Vec<_>>(), expected);
        let read = parse_asc(&text).expect("reads");
        assert_eq!(read.tiers[0].indices, indices);
        assert_eq!(read.tiers[0].index_names(), names);
    }
}

/// A duplicate `y` or `I` line warns like a duplicate `g` line, and the last one wins.
#[test]
fn a_duplicate_symmetry_or_refractive_index_line_warns() {
    let schedule =
        parse_asc("GemCad 5.0\ng 96 0\ny 1 n\ny 4 y\nI 1.54\nI 1.76\na 41 0.5 0\n").expect("parse");
    assert_eq!(schedule.symmetry_order, 4);
    assert_eq!(schedule.refractive_index, 1.76);
    assert_eq!(schedule.warnings.len(), 2, "{:?}", schedule.warnings);
}

/// The banner keyword is read in any letter case.
#[test]
fn the_banner_keyword_is_case_insensitive() {
    let schedule = parse_asc("GEMCAD 5.0\ng 96 0\ny 1 n\nI 1.54\na 41 0.5 0\n").expect("parse");
    assert_eq!(schedule.gemcad_version, "5.0");
    assert!(schedule.warnings.is_empty(), "{:?}", schedule.warnings);
}

/// A name that is a record keyword, wrapped onto the line after its `n` marker, is
/// still the name.
#[test]
fn a_keyword_named_facet_wrapped_after_its_marker_is_the_name() {
    let schedule = parse_with("a 41 0.5 3 n\ng\n9 15\n");
    assert_eq!(schedule.tiers[0].name, "g");
    assert_eq!(schedule.tiers[0].indices, vec![3.0, 9.0, 15.0]);
}

/// The first token after an `n` marker at the end of a line is the facet name
/// whatever it reads like, and the rest of that line continues the record.
#[test]
fn a_name_wrapped_after_its_marker_is_the_name_whatever_follows_it() {
    // Keyword names with indices after them: the line is not a record of its own.
    for keyword in ["g", "y", "I", "H", "F", "a"] {
        let schedule = parse_with(&format!("a 41 0.5 3 n\n{keyword} 9 15\n"));
        assert_eq!(schedule.tiers.len(), 1, "{keyword}");
        assert_eq!(schedule.tiers[0].name, keyword);
        assert_eq!(schedule.tiers[0].indices, vec![3.0, 9.0, 15.0], "{keyword}");
        assert_eq!(schedule.gear_teeth, 96, "{keyword}");
        assert_eq!(schedule.refractive_index, 1.54, "{keyword}");
        assert!(schedule.headers.is_empty(), "{keyword}");
        assert!(schedule.footnotes.is_empty(), "{keyword}");
        assert!(
            schedule.warnings.is_empty(),
            "{keyword}: {:?}",
            schedule.warnings
        );
    }
    // An ordinary name followed by indices is not free text.
    let schedule = parse_with("a 41 0.5 3 n\nCrown 9 15\n");
    assert_eq!(schedule.tiers.len(), 1);
    assert_eq!(schedule.tiers[0].name, "Crown");
    assert_eq!(schedule.tiers[0].indices, vec![3.0, 9.0, 15.0]);
    assert!(schedule.warnings.is_empty(), "{:?}", schedule.warnings);
    // A second marker and the notes on the wrapped line.
    let schedule = parse_with("a 41 0.5 3 n\ng 9 n P2 15 G cut to meet\n");
    assert_eq!(schedule.tiers.len(), 1);
    assert_eq!(schedule.tiers[0].name, "g/P2");
    assert_eq!(schedule.tiers[0].names(), vec!["g", "P2"]);
    assert_eq!(schedule.tiers[0].indices, vec![3.0, 9.0, 15.0]);
    assert_eq!(schedule.tiers[0].notes, "cut to meet");
    // Control: a complete name followed by a keyword line still ends the record.
    let schedule = parse_with("a 41 0.5 3 n P1\ng 64 0\n");
    assert_eq!(schedule.tiers.len(), 1);
    assert_eq!(schedule.tiers[0].name, "P1");
    assert_eq!(schedule.gear_teeth, 64);
    // A comment line between the marker and the name is skipped.
    let schedule = parse_with("a 41 0.5 3 n\n; note\ng 9\n");
    assert_eq!(schedule.tiers[0].name, "g");
    assert_eq!(schedule.tiers[0].indices, vec![3.0, 9.0]);
}

/// A trailing note that starts with `Infinity` or `NaN` is free text, not a
/// continuation line of the last tier.
#[test]
fn trailing_text_starting_with_inf_or_nan_is_a_warning_not_an_error() {
    for text in ["Infinity cut, 1999", "Nan Smith design", "inf"] {
        let schedule = parse_asc(&format!("{HDR}a 41 0.5 3\n{text}\n")).expect("must parse");
        assert_eq!(schedule.tiers[0].indices, vec![3.0], "{text}");
        assert_eq!(schedule.warnings.len(), 1, "{text}");
        assert!(schedule.warnings[0].contains("free text"), "{text}");
    }
}

/// A continuation line that starts with a Unicode minus is a continuation.
#[test]
fn a_continuation_starting_with_a_unicode_minus_is_read() {
    let schedule = parse_with("a 41 0.5 3\n\u{2212}2 5\n");
    assert_eq!(schedule.tiers[0].indices, vec![3.0, -2.0, 5.0]);
}

/// Real corpus lines survive parse -> write unchanged apart from the writer's
/// numeric formatting: every name stays at the index it followed, and the culet
/// keeps `GemCAD`'s `-0 -<mast>` form.
#[test]
fn corpus_tier_lines_round_trip_byte_for_byte() {
    let cases = [
        (
            "a -90.00 0.7169 18 n G10 78 n G10",
            "a -90 0.7169 18 n G10 78 n G10",
        ),
        (
            "a -90.000000 0.78956831 36 12 84 n G1 60 n G1 G Set stone size.",
            "a -90 0.78956831 36 12 84 n G1 60 n G1 G Set stone size.",
        ),
        (
            "a -41.000000 0.64991234 92 n 1 84 76 68 60 52 44 36 28 20 12 4",
            "a -41 0.64991234 92 n 1 84 76 68 60 52 44 36 28 20 12 4",
        ),
        (
            "a -0.000000 -0.76837424 96 n F G SMALL CULET FACET",
            "a -0 -0.76837424 96 n F G SMALL CULET FACET",
        ),
        ("a 0.00 -0.368 0", "a -0 -0.368 0"),
        ("a 0.000000 0.57655827 96 n T", "a 0 0.57655827 96 n T"),
    ];
    for (input, expected) in cases {
        let schedule = parse_with(&format!("{input}\n"));
        let lines = written_tier_lines(&schedule);
        assert_eq!(lines, vec![expected.to_string()], "input {input:?}");
        // And the written line is a fixed point.
        let reparsed = parse_with(&format!("{expected}\n"));
        assert_eq!(reparsed, schedule, "input {input:?}");
        assert_eq!(written_tier_lines(&reparsed), vec![expected.to_string()]);
    }
}

/// `index_names` records each name at the index it follows; `name` folds them.
#[test]
fn two_names_on_one_tier_keep_their_positions_and_fold_into_name() {
    let schedule = parse_with(TWO_NAMES_TIER_LINE);
    let tier = &schedule.tiers[0];
    assert_eq!(tier.name, "c/d");
    assert_eq!(
        tier.index_names,
        vec![(0, "c".to_string()), (3, "d".to_string())]
    );
    assert_eq!(
        written_tier_lines(&schedule),
        vec!["a -40 0.49897 92 n c 84 76 94 n d 90 86 G Meet girdle".to_string()]
    );
}

/// A name written before any index binds to position 0.
#[test]
fn a_name_before_any_index_binds_to_position_zero() {
    let schedule = parse_with("a 0.000000 0.44755829 n U\n");
    assert_eq!(schedule.tiers[0].index_names, vec![(0, "U".to_string())]);
    assert_eq!(
        written_tier_lines(&schedule),
        vec!["a 0 0.44755829 n U".to_string()]
    );
}

/// A tier authored in the editor carries a `name` but no recorded positions:
/// the name goes after the FIRST index, `GemCAD`'s default label placement.
#[test]
fn an_editor_authored_tier_writes_its_name_after_the_first_index() {
    let schedule = AscSchedule {
        gemcad_version: "5.0".to_string(),
        gear_teeth: 96,
        symmetry_order: 1,
        refractive_index: 1.54,
        tiers: vec![AscTier {
            angle_deg: -41.0,
            mast: 0.6,
            name: "P1".to_string(),
            indices: vec![3.0, 9.0, 15.0],
            ..AscTier::default()
        }],
        ..AscSchedule::default()
    };
    assert_eq!(
        written_tier_lines(&schedule),
        vec!["a -41 0.6 3 n P1 9 15".to_string()]
    );
}

/// The editor's templates author the culet as `-0.0` with no index; the writer
/// must emit `GemCAD`'s own form (negative distance, one index = the gear tooth
/// count), and the parser must read that back as the same culet.
#[test]
fn an_editor_culet_without_indices_writes_gemcads_culet_form() {
    let schedule = AscSchedule {
        gemcad_version: "5.0".to_string(),
        gear_teeth: -96,
        symmetry_order: 8,
        mirror: true,
        refractive_index: 2.417,
        tiers: vec![AscTier {
            angle_deg: -0.0,
            mast: 0.88,
            name: "Culet".to_string(),
            ..AscTier::default()
        }],
        ..AscSchedule::default()
    };
    assert_eq!(
        written_tier_lines(&schedule),
        vec!["a -0 -0.88 96 n Culet".to_string()]
    );

    let written = to_asc_string(&schedule).expect("must write");
    let reparsed = parse_asc(&written).expect("must reparse");
    let culet = &reparsed.tiers[0];
    assert!(culet.is_culet());
    assert_eq!(culet.mast, 0.88);
    assert_eq!(culet.indices, vec![96.0]);
    assert_eq!(culet.name, "Culet");
}

/// `g96 0.0`, `y8y` and `I1.54`: each glued keyword is split with a warning
/// instead of failing the whole file.
#[test]
fn glued_keywords_are_split_with_a_warning() {
    let cases = [
        ("g96 0.0\ny 1 n\nI 1.54\n", 96, 1, false, 1.54),
        ("g 96 0.0\ny8y\nI 1.54\n", 96, 8, true, 1.54),
        ("g 64 0\ny 2 n\nI1.76\n", 64, 2, false, 1.76),
    ];
    for (header, gear, order, mirror, ri) in cases {
        let content = format!("GemCad 5.0\n{header}a 41 0.5 0\n");
        let schedule = parse_asc(&content).unwrap_or_else(|e| panic!("{header:?}: {e}"));
        assert_eq!(schedule.gear_teeth, gear, "{header:?}");
        assert_eq!(schedule.symmetry_order, order, "{header:?}");
        assert_eq!(schedule.mirror, mirror, "{header:?}");
        assert_eq!(schedule.refractive_index, ri, "{header:?}");
        assert_eq!(schedule.warnings.len(), 1, "{header:?}");
        assert!(schedule.warnings[0].contains("glued"), "{header:?}");
    }
}

/// A word that merely starts with a keyword letter is not split.
#[test]
fn a_word_starting_with_a_keyword_letter_is_not_split() {
    let schedule =
        parse_asc("GemCad 5.0\ngear 96\ng 96 0\ny 1 n\nI 1.54\na 41 0.5 0\n").expect("must parse");
    assert_eq!(schedule.gear_teeth, 96);
    assert_eq!(schedule.warnings.len(), 1);
    assert!(schedule.warnings[0].contains("unrecognized line"));
}

/// An unknown line (a possible preform record) is skipped with a warning, not
/// silently.
#[test]
fn an_unrecognized_line_outside_any_tier_warns() {
    let schedule =
        parse_asc("GemCad 5.0\ng 96 0\ny 1 n\nI 1.54\nP 1 2 3\na 41 0.5 0\n").expect("must parse");
    assert_eq!(schedule.tiers.len(), 1);
    assert_eq!(schedule.warnings.len(), 1);
    assert!(schedule.warnings[0].contains("P 1 2 3"));
}

/// The Unicode minus the manuals' typeset examples use reads as `-`.
#[test]
fn unicode_minus_reads_as_minus() {
    let schedule = parse_with("a \u{2212}41.5 0.6 3 \u{2212}2\n");
    assert_eq!(schedule.tiers[0].angle_deg, -41.5);
    assert_eq!(schedule.tiers[0].indices, vec![3.0, -2.0]);
}
