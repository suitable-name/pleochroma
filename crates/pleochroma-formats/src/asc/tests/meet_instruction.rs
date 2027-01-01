//! Tests for [`super::super::MeetInstruction`] parsing (via the crate-private
//! `parse_meet_instruction`) and [`super::super::AscTier::names`].

use super::{
    super::{MeetInstruction, meet_instruction::parse_meet_instruction, parse_asc},
    fixtures::ASC_TWO_NAMES_ONE_TIER,
};

#[test]
fn parses_meet_instruction_with_comma_separated_names() {
    let schedule = parse_asc(
        "GemCad 5.0\ng 96 0.0\ny 1 n\nI 1.72\nH Test\n\
         a -90.000000 0.58736554 69 n G2 27 G Meet P1, P2, G1\n",
    )
    .expect("must parse");
    let instr = schedule.tiers[0]
        .meet_instruction()
        .expect("must have a G note");
    assert_eq!(
        instr,
        MeetInstruction::Meet(vec!["P1".to_string(), "P2".to_string(), "G1".to_string()])
    );
}

#[test]
fn parses_meet_instruction_with_whitespace_separated_names() {
    let instr = parse_meet_instruction("Meet P2 P3 P5").expect("must parse");
    assert_eq!(
        instr,
        MeetInstruction::Meet(vec!["P2".to_string(), "P3".to_string(), "P5".to_string()])
    );
}

/// Real corpus prose drops connector words that were never facet names -- see
/// `extract_meet_names`'s doc comment.
#[test]
fn parses_meet_instruction_drops_connector_words() {
    assert_eq!(
        parse_meet_instruction("Meet 2 and the culet"),
        Some(MeetInstruction::Meet(vec![
            "2".to_string(),
            "culet".to_string()
        ]))
    );
    assert_eq!(
        parse_meet_instruction("Meet P1 or P2"),
        Some(MeetInstruction::Meet(vec![
            "P1".to_string(),
            "P2".to_string()
        ]))
    );
    // Lowercase single-letter facet names are common in this corpus and must
    // never be dropped, even though "a"/"an" are also articles.
    assert_eq!(
        parse_meet_instruction("Meet a and b"),
        Some(MeetInstruction::Meet(vec![
            "a".to_string(),
            "b".to_string()
        ]))
    );
}

/// Connector words are dropped in any letter case; names keep their case.
#[test]
fn connector_words_are_dropped_in_any_letter_case() {
    let names = |text: &str| match parse_meet_instruction(text) {
        Some(MeetInstruction::Meet(names)) => names,
        other => panic!("{text:?} read as {other:?}"),
    };
    assert_eq!(names("MEET P1 AND P2"), ["P1", "P2"]);
    assert_eq!(names("Meet The Points P1, P2 And G1"), ["P1", "P2", "G1"]);
    assert_eq!(names("MEETS AT POINT C1 WITH C2"), ["C1", "C2"]);
    assert_eq!(names("meet OF TO OR P3"), ["P3"]);
    assert_eq!(names("MEET a AND A"), ["a", "A"]);
    assert_eq!(names("meet An P1"), ["An", "P1"]);
    let schedule =
        parse_asc("g 96 0\ny 1 n\nI 1.54\na 41 0.5 3 n C1 G MEET P1 AND P2\n").expect("must parse");
    assert_eq!(
        schedule.tiers[0].meet_instruction(),
        Some(MeetInstruction::Meet(vec![
            "P1".to_string(),
            "P2".to_string()
        ]))
    );
}

/// The verb is a whole word: `Meets` and `Meeting` are the verb, `Meetpoint` too, and
/// the connector words around the names are dropped rather than read as names.
#[test]
fn meet_verb_is_a_word_and_connectors_are_dropped() {
    let names = |text: &str| match parse_meet_instruction(text) {
        Some(MeetInstruction::Meet(names)) => names,
        other => panic!("{text:?} read as {other:?}"),
    };
    assert_eq!(names("Meets P1, P2"), ["P1", "P2"]);
    assert_eq!(names("Meeting P1, P2"), ["P1", "P2"]);
    assert_eq!(names("MEET P1"), ["P1"]);
    assert_eq!(names("Meetpoint C1 C2"), ["C1", "C2"]);
    assert_eq!(names("Meet at P1 with P2"), ["P1", "P2"]);
    assert_eq!(names("Meet point of C1 to C2"), ["C1", "C2"]);
    // Facet names glued to the verb, as real files write them.
    assert_eq!(names("Meet1"), ["1"]);
    assert_eq!(names("MeetG1"), ["G1"]);
    // A longer word that merely starts with "meet" is not the verb.
    assert_eq!(
        parse_meet_instruction("Meetings are fun"),
        Some(MeetInstruction::Other("Meetings are fun".to_string()))
    );
    assert_eq!(
        parse_meet_instruction("Meety"),
        Some(MeetInstruction::Other("Meety".to_string()))
    );
}

/// A name glued to the verb keeps its letter. Fails when the leading word
/// `meets` is taken as the verb first (`MeetS1` then names `1`); the spaced forms fail when
/// the plural verb is rejected instead.
#[test]
fn a_name_glued_to_the_verb_keeps_its_letter() {
    for (note, expected) in [
        ("MeetS1", &["S1"][..]),
        ("Meets S1", &["S1"]),
        ("meets1", &["s1"]),
        ("Meet1", &["1"]),
        ("Meets 1", &["1"]),
        ("MeetS12, P2", &["S12", "P2"]),
    ] {
        let text = format!("g 96 0\ny 1 n\nI 1.54\na 41 0.5 3 n C1 G {note}\n");
        let schedule = parse_asc(&text).expect("parses");
        let Some(MeetInstruction::Meet(names)) = schedule.tiers[0].meet_instruction() else {
            panic!("{note:?} must read as a meet");
        };
        assert_eq!(names, expected, "{note}");
    }
}

#[test]
fn parses_meet_instruction_with_four_named_facets() {
    let instr = parse_meet_instruction("Meet G1, G2, C1, C2").expect("must parse");
    assert_eq!(
        instr,
        MeetInstruction::Meet(vec![
            "G1".to_string(),
            "G2".to_string(),
            "C1".to_string(),
            "C2".to_string()
        ])
    );
}

#[test]
fn classifies_real_corpus_notes_text() {
    // Verbatim or near-verbatim notes from the corpus.
    assert_eq!(
        parse_meet_instruction("Cut to mast depth X."),
        Some(MeetInstruction::Other("Cut to mast depth X.".to_string()))
    );
    assert_eq!(
        parse_meet_instruction("Set stone size."),
        Some(MeetInstruction::ScaleReference)
    );
    assert_eq!(
        parse_meet_instruction("Set girdle width."),
        Some(MeetInstruction::ScaleReference)
    );
    assert_eq!(
        parse_meet_instruction("Establish girdle thickness"),
        Some(MeetInstruction::ScaleReference)
    );
    // Anchor texts written by the cutting sheet classify as scale references.
    assert_eq!(
        parse_meet_instruction("Set girdle line."),
        Some(MeetInstruction::ScaleReference)
    );
    assert_eq!(
        parse_meet_instruction("Set table size."),
        Some(MeetInstruction::ScaleReference)
    );
    assert_eq!(
        parse_meet_instruction("TCP"),
        Some(MeetInstruction::CutToCenterpoint)
    );
    assert_eq!(
        parse_meet_instruction("Cut to centerpoint."),
        Some(MeetInstruction::CutToCenterpoint)
    );
    assert_eq!(
        parse_meet_instruction("Level girdle."),
        Some(MeetInstruction::LevelGirdle)
    );
    assert_eq!(
        parse_meet_instruction("GMP"),
        Some(MeetInstruction::GirdleMeetPoint)
    );
    assert_eq!(
        parse_meet_instruction("Meet girdle"),
        Some(MeetInstruction::Meet(vec!["girdle".to_string()]))
    );
    assert_eq!(
        parse_meet_instruction("Or continuous girdle"),
        Some(MeetInstruction::Other("Or continuous girdle".to_string()))
    );
    assert_eq!(parse_meet_instruction(""), None);
}

/// The centerpoint and girdle-meet-point spellings, and the verb-first precedence: a leading
/// Meet verb wins over every other reading.
#[test]
fn classifies_centerpoint_spellings_and_pins_the_meet_first_rule() {
    for text in ["Cut to TCP", "Cut to PCP", "PCP", "Cut to center point"] {
        assert_eq!(
            parse_meet_instruction(text),
            Some(MeetInstruction::CutToCenterpoint),
            "{text}"
        );
    }
    assert_eq!(
        parse_meet_instruction("Girdle meet point"),
        Some(MeetInstruction::GirdleMeetPoint)
    );
    assert_eq!(
        parse_meet_instruction("Meetpoints C1 C2"),
        Some(MeetInstruction::Meet(vec![
            "C1".to_string(),
            "C2".to_string()
        ]))
    );
    // The verb runs first: `girdle` is a name the meet solver resolves to the girdle tier.
    assert_eq!(
        parse_meet_instruction("Meet girdle point"),
        Some(MeetInstruction::Meet(vec!["girdle".to_string()]))
    );
    assert_eq!(
        parse_meet_instruction("Meet GMP"),
        Some(MeetInstruction::Meet(vec!["GMP".to_string()]))
    );
    assert!(matches!(
        parse_meet_instruction("Meet P1, set stone size"),
        Some(MeetInstruction::Meet(names)) if names[0] == "P1"
    ));
}

#[test]
fn tier_names_splits_joined_names() {
    let schedule = parse_asc(ASC_TWO_NAMES_ONE_TIER).expect("must parse");
    assert_eq!(schedule.tiers[0].names(), vec!["c", "d"]);
}
