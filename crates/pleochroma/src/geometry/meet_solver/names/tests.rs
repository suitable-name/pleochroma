//! Tests of the meet-name resolver: the rules on small synthetic designs, and the same
//! checks on published designs when the design library holds them.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use super::*;
use crate::geometry::meet_solver::{MeetConstraint, meet_tier_inputs_from_asc};
use pleochroma_formats::asc::parse_asc;
use pleochroma_vault::test_designs::{self, TestDesign};

/// Convenience: a `MeetExisting` tier with the given angle/indices/names.
pub(super) fn tier(angle_deg: f64, indices: &[f64], names: &[&str]) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices: indices.to_vec(),
        constraint: MeetConstraint::MeetExisting,
        names: names.iter().map(|s| (*s).to_string()).collect(),
        pick: None,
    }
}

/// A small letters-and-girdle design:
/// pavilion tiers named "1"/"2", an unnamed girdle wall, crown tiers "A"/"B",
/// and a flat table tier named "T".
fn resolver_fixture() -> Vec<MeetTierInput> {
    vec![
        tier(-42.0, &[8.0, 24.0], &["1"]),
        tier(-90.0, &[8.0, 24.0], &[]),
        tier(-50.0, &[16.0], &["2"]),
        tier(41.0, &[8.0, 24.0], &["A"]),
        tier(30.0, &[16.0], &["B"]),
        tier(0.0, &[], &["T"]),
    ]
}

/// The public resolver entries have no cancellation (`NeverStops` has an uninhabited
/// error, so no `expect` is needed); the checked entries still report a cancellation.
#[test]
fn the_uncancellable_resolver_entries_agree_with_the_checked_ones() {
    use std::sync::atomic::AtomicBool;

    let tiers = resolver_fixture();
    let names: Vec<String> = ["1-2-G1", "at"].iter().map(|s| (*s).to_string()).collect();
    let r = MeetNameResolver::new(&tiers);
    let live = SolveControl::default();
    assert_eq!(
        r.resolve_names_with(&names, &live),
        Ok(r.resolve_names(&names))
    );
    let cancel = AtomicBool::new(true);
    let cancelled = SolveControl::with_cancel(&cancel);
    assert_eq!(
        r.resolve_names_with(&names, &cancelled),
        Err(SolveError::Cancelled)
    );
    assert!(MeetNameResolver::with_blocks(&tiers, &classify_blocks(&tiers), &cancelled).is_err());
}

#[test]
fn resolver_exact_match_always_wins_over_fallbacks() {
    // A design whose girdle tier is *named* "g": the bare-"g" girdle fallback
    // must never shadow the real name (here they coincide, but the exact match
    // must also win for a tier named "g" that is NOT the girdle).
    let mut tiers = resolver_fixture();
    tiers[4].names = vec!["g".to_string()]; // crown tier named "g"
    let r = MeetNameResolver::new(&tiers);
    assert_eq!(r.resolve_token("g"), TokenResolution::Tiers(vec![4]));
}

#[test]
fn resolver_case_insensitive_and_girdle_fallbacks() {
    let tiers = resolver_fixture();
    let r = MeetNameResolver::new(&tiers);
    // Case-insensitive: "a" -> the tier named "A".
    assert_eq!(r.resolve_token("a"), TokenResolution::Tiers(vec![3]));
    // Unnamed girdle wall, referenced three common ways.
    assert_eq!(r.resolve_token("girdle"), TokenResolution::Tiers(vec![1]));
    assert_eq!(r.resolve_token("g"), TokenResolution::Tiers(vec![1]));
    assert_eq!(r.resolve_token("G1"), TokenResolution::Tiers(vec![1]));
}

#[test]
fn resolver_splits_compound_vertex_specs() {
    let tiers = resolver_fixture();
    let r = MeetNameResolver::new(&tiers);
    // "1-2-G1": pavilion tiers "1" and "2" plus the unnamed girdle.
    assert_eq!(
        r.resolve_token("1-2-G1"),
        TokenResolution::Tiers(vec![0, 2, 1])
    );
    // A component that resolves nowhere makes the token partial, keeping the
    // resolved subset.
    assert_eq!(r.resolve_token("1-Z9"), TokenResolution::Partial(vec![0]));
}

#[test]
fn resolver_ignores_point_references_and_prose() {
    let tiers = resolver_fixture();
    let r = MeetNameResolver::new(&tiers);
    for word in ["PCP", "TCP", "at", "corner", "index", "Level"] {
        assert_eq!(
            r.resolve_token(word),
            TokenResolution::Ignorable,
            "{word:?} should be ignorable"
        );
    }
    // "culet" on a pointed pavilion (no flat culet tier) names the closing
    // point, not a facet.
    assert_eq!(r.resolve_token("culet"), TokenResolution::Ignorable);
    // "Meet at corner of 1-2-G1" resolves fully: prose ignorable, spec split.
    let names: Vec<String> = ["at", "corner", "of", "1-2-G1"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let resolved = r.resolve_names(&names);
    assert!(resolved.fully);
    assert_eq!(resolved.refs, vec![0, 1, 2]);
    // Prose alone resolves nothing, and must not count as "fully resolved".
    let prose: Vec<String> = ["at", "corner"].iter().map(|s| (*s).to_string()).collect();
    let resolved = r.resolve_names(&prose);
    assert!(!resolved.fully);
    assert_eq!(resolved.refs, Vec::<usize>::new());
}

#[test]
fn resolver_strips_side_prefix_and_plural() {
    let mut tiers = resolver_fixture();
    tiers[4].names = vec!["Star".to_string()];
    let r = MeetNameResolver::new(&tiers);
    // "P1" stated where the pavilion tiers are named bare "1".
    assert_eq!(r.resolve_token("P1"), TokenResolution::Tiers(vec![0]));
    // The prefix must respect the block: "C1" must NOT match pavilion "1"
    // (no crown tier is named "1" here, and there is nothing else to find).
    assert_eq!(r.resolve_token("C1"), TokenResolution::Unresolved);
    // "Stars" -> the tier named "Star".
    assert_eq!(r.resolve_token("Stars"), TokenResolution::Tiers(vec![4]));
}

#[test]
fn resolver_finds_flat_table_when_referenced_by_word() {
    let tiers = resolver_fixture();
    let r = MeetNameResolver::new(&tiers);
    // The flat crown tier is named "T", but prose says "table".
    assert_eq!(r.resolve_token("table"), TokenResolution::Tiers(vec![5]));
}

#[test]
fn resolver_matches_legacy_123_abc_to_modern_labels() {
    let mut tiers = resolver_fixture();
    // Rename tiers to the P/C-prefixed labels:
    tiers[0].names = vec!["P1".to_string()];
    tiers[2].names = vec!["P2".to_string()];
    tiers[3].names = vec!["C1".to_string()];
    tiers[4].names = vec!["C2".to_string()];
    let r = MeetNameResolver::new(&tiers);

    // Bare labels "1" and "2" resolve to P1 and P2
    assert_eq!(r.resolve_token("1"), TokenResolution::Tiers(vec![0]));
    assert_eq!(r.resolve_token("2"), TokenResolution::Tiers(vec![2]));

    // Letters "A" and "B" resolve to C1 and C2
    assert_eq!(r.resolve_token("A"), TokenResolution::Tiers(vec![3]));
    assert_eq!(r.resolve_token("a"), TokenResolution::Tiers(vec![3]));
    assert_eq!(r.resolve_token("B"), TokenResolution::Tiers(vec![4]));
    assert_eq!(r.resolve_token("b"), TokenResolution::Tiers(vec![4]));
}

/// With crown tiers `C1`..`C8` and a girdle, the bare letter `"G"` is the seventh
/// crown tier; `"girdle"` and `"G1"` still name the girdle.
#[test]
fn a_bare_letter_reached_by_the_crown_labels_is_not_the_girdle() {
    let mut tiers = vec![tier(90.0, &[8.0, 24.0], &["G1"])];
    for k in 1..=8u8 {
        tiers.push(tier(20.0 + f64::from(k), &[16.0], &[&format!("C{k}")]));
    }
    let r = MeetNameResolver::new(&tiers);
    assert_eq!(r.resolve_token("G"), TokenResolution::Tiers(vec![7]));
    assert_eq!(r.resolve_token("g"), TokenResolution::Tiers(vec![7]));
    assert_eq!(r.resolve_token("girdle"), TokenResolution::Tiers(vec![0]));
    // Exact name match still wins for the girdle's own name.
    assert_eq!(r.resolve_token("G1"), TokenResolution::Tiers(vec![0]));
    // Without a crown tier `C7`, "G" is still the girdle.
    tiers.truncate(7);
    let r = MeetNameResolver::new(&tiers);
    assert_eq!(r.resolve_token("G"), TokenResolution::Tiers(vec![0]));
}

/// A design without a tier at 85 degrees or more has no girdle for `"girdle"`,
/// `"G"` and `"G1"` to name; a scale-reference table or crown tier is not one.
#[test]
fn a_design_without_a_girdle_tier_has_no_girdle_name() {
    let mut tiers = vec![
        tier(0.0, &[], &["T"]),
        tier(40.0, &[8.0, 24.0], &["C1"]),
        tier(-41.0, &[8.0, 24.0], &["P1"]),
    ];
    tiers[0].constraint = MeetConstraint::ScaleReference(0.5);
    let r = MeetNameResolver::new(&tiers);
    assert_eq!(r.resolve_token("girdle"), TokenResolution::Unresolved);
    assert_eq!(r.resolve_token("G1"), TokenResolution::Unresolved);
    assert_eq!(r.resolve_token("G"), TokenResolution::Unresolved);
}

/// The published designs the library checks run on.
const LIBRARY_DESIGNS: [TestDesign; 7] = [
    TestDesign::RoundTrichecker12,
    TestDesign::Rbc445,
    TestDesign::CamsPortuguese,
    TestDesign::ForFun,
    TestDesign::LargeTexasStar,
    TestDesign::ShahReplica,
    TestDesign::Pentalume,
];

/// The designs of [`LIBRARY_DESIGNS`] that `library` holds, as meet tier inputs. A missing
/// one is named on `report` (a skip); a present one that does not parse is an error.
fn library_designs_from(
    library: Option<&Path>,
    report: &mut dyn Write,
) -> Result<Vec<(TestDesign, Vec<MeetTierInput>)>, String> {
    let mut designs = Vec::new();
    for design in LIBRARY_DESIGNS {
        let Some(text) = test_designs::asc_reporting(library, design, report) else {
            continue;
        };
        let schedule = parse_asc(&text)
            .map_err(|error| format!("{} does not parse: {error}", design.name()))?;
        designs.push((design, meet_tier_inputs_from_asc(&schedule)));
    }
    Ok(designs)
}

/// The designs of this machine's library; the skips go past libtest's output capture.
fn library_designs() -> Vec<(TestDesign, Vec<MeetTierInput>)> {
    library_designs_from(
        test_designs::library_path().as_deref(),
        &mut std::io::stderr(),
    )
    .expect("every design the library holds parses")
}

/// Says, past libtest's output capture, that `test` had no library design to run on.
fn report_no_library_design(test: &str) {
    writeln!(
        std::io::stderr(),
        "skipped: {test}: no design of the design library is available"
    )
    .expect("the skip line is written");
}

/// A name a crown label or a bare letter rule could read: a single letter, or `C` and digits.
fn is_crown_label_or_letter(name: &str) -> bool {
    let b = name.as_bytes();
    (b.len() == 1 && b[0].is_ascii_alphabetic())
        || (b.len() > 1
            && b[0].eq_ignore_ascii_case(&b'c')
            && b[1..].iter().all(u8::is_ascii_digit))
}

/// Relabels the crown facets of a design `C1`, `C2`, ... in file order (padding with copies
/// of the last one up to `min_crown`), dropping every other tier's letter or `C`-number
/// names. Returns the new tiers and the crown tiers' indices; no crown facet gives an empty
/// index list.
fn with_crown_labels(
    mut tiers: Vec<MeetTierInput>,
    min_crown: usize,
) -> (Vec<MeetTierInput>, Vec<usize>) {
    let blocks = classify_blocks(&tiers);
    let mut crown: Vec<usize> = (0..tiers.len())
        .filter(|&i| {
            blocks[i] == Block::Crown && tiers[i].angle_deg > 0.0 && !tiers[i].indices.is_empty()
        })
        .collect();
    for t in &mut tiers {
        t.names.retain(|n| !is_crown_label_or_letter(n));
    }
    let Some(&last) = crown.last() else {
        return (tiers, crown);
    };
    while crown.len() < min_crown {
        let copy = tiers[last].clone();
        tiers.push(copy);
        crown.push(tiers.len() - 1);
    }
    for (k, &i) in crown.iter().enumerate() {
        tiers[i].names = vec![format!("C{}", k + 1)];
    }
    (tiers, crown)
}

/// Relabels the crown of `tiers` to at least eight `C` tiers and checks every bare letter
/// the labels reach, in both cases, and that `"girdle"` still names a tier outside the
/// crown. Returns the number of letters checked (0: the design has no crown facet).
fn check_bare_crown_letters(tiers: Vec<MeetTierInput>) -> usize {
    let (tiers, crown) = with_crown_labels(tiers, 8);
    if crown.is_empty() {
        return 0;
    }
    assert!(crown.len() >= 8, "padded to eight crown tiers");
    let r = MeetNameResolver::new(&tiers);
    let mut checked = 0;
    for (k, &want) in crown.iter().enumerate().take(26) {
        let upper = char::from(b'A' + u8::try_from(k).expect("few crown tiers"));
        for letter in [upper, upper.to_ascii_lowercase()] {
            assert_eq!(
                r.resolve_token(&letter.to_string()),
                TokenResolution::Tiers(vec![want]),
                "letter {letter:?} names crown tier C{}",
                k + 1
            );
            checked += 1;
        }
    }
    if let Some(g) = r.name_match("girdle").or(r.girdle_tier) {
        assert_eq!(r.resolve_token("girdle"), TokenResolution::Tiers(vec![g]));
        assert!(!crown.contains(&g), "the girdle is no crown tier");
    }
    checked
}

/// Takes every girdle tier (85 degrees or more) and girdle name away from `tiers`, makes
/// the first tier a scale reference, and checks that no girdle word names a tier. Returns
/// whether the bare `"G"` was checked too (false: the design's `C7` takes it).
fn check_no_girdle_fallback(mut tiers: Vec<MeetTierInput>) -> bool {
    for t in &mut tiers {
        if t.angle_deg.abs() >= 85.0 {
            t.angle_deg = 80.0_f64.copysign(t.angle_deg);
        }
        t.names.retain(|n| {
            let lower = n.to_ascii_lowercase();
            !(lower.contains("girdle")
                || (lower.starts_with('g') && lower[1..].bytes().all(|b| b.is_ascii_digit())))
        });
    }
    tiers[0].constraint = MeetConstraint::ScaleReference(0.5);
    let r = MeetNameResolver::new(&tiers);
    assert_eq!(r.girdle_tier, None);
    for token in ["girdle", "Girdle", "G1", "g2"] {
        assert_eq!(
            r.resolve_token(token),
            TokenResolution::Unresolved,
            "{token:?} names no tier without a girdle"
        );
    }
    if r.bare_letter_crown_tier("G").is_some() {
        return false;
    }
    assert_eq!(r.resolve_token("G"), TokenResolution::Unresolved);
    true
}

/// The crown-letter checks of the library test, on a synthetic
/// design that runs on every machine. Fails when the girdle wins over a `C` label (the
/// letter `"g"` then names the girdle) or when the relabeling finds no crown.
#[test]
fn the_crown_letter_checks_run_on_a_synthetic_design() {
    let tiers = vec![
        tier(90.0, &[8.0, 24.0], &["girdle"]),
        tier(41.0, &[8.0, 24.0], &["A"]),
        tier(30.0, &[16.0], &["B"]),
        tier(-42.0, &[8.0], &["1"]),
    ];
    assert_eq!(check_bare_crown_letters(tiers), 16);
    let no_crown = vec![tier(90.0, &[8.0], &[]), tier(-42.0, &[8.0], &["1"])];
    assert_eq!(check_bare_crown_letters(no_crown), 0);
}

/// The girdle-fallback checks of the library test, on synthetic
/// designs with and without a `C7`. Fails when a tier below 85 degrees stands in for the
/// girdle.
#[test]
fn the_girdle_fallback_checks_run_on_a_synthetic_design() {
    let mut tiers = vec![
        tier(0.0, &[], &["T"]),
        tier(90.0, &[8.0], &["G1", "girdle"]),
        tier(-88.0, &[8.0], &[]),
        tier(40.0, &[8.0], &["C1"]),
    ];
    assert!(
        check_no_girdle_fallback(tiers.clone()),
        "no C7: G is checked"
    );
    tiers.push(tier(30.0, &[8.0], &["C7"]));
    assert!(!check_no_girdle_fallback(tiers.clone()), "C7 takes G");
    assert_eq!(
        MeetNameResolver::new(&tiers).resolve_token("G"),
        TokenResolution::Tiers(vec![4])
    );
}

/// A fresh path for a synthetic design library of this test process.
fn scratch_library(tag: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "pleochroma_meet_names_{}_{tag}.sqlite",
        std::process::id()
    ));
    if path.exists() {
        std::fs::remove_file(&path).expect("remove the library of an earlier run");
    }
    path
}

/// An absent library, a library with one of the designs and a
/// library whose design is malformed are three different outcomes. Fails when a parse
/// failure is dropped (the malformed case then reads as absent) or a missing design is not
/// named. The designs are synthetic.
#[test]
fn the_library_source_tells_absent_partial_and_malformed_apart() {
    let names_of = |designs: Vec<(TestDesign, Vec<MeetTierInput>)>| {
        designs.into_iter().map(|(d, _)| d).collect::<Vec<_>>()
    };

    let mut report = Vec::new();
    assert_eq!(
        library_designs_from(None, &mut report).map(names_of),
        Ok(Vec::new())
    );
    let lines = String::from_utf8(report).expect("the skip lines are UTF-8");
    assert_eq!(lines.lines().count(), LIBRARY_DESIGNS.len());
    assert!(lines.lines().all(|line| line.starts_with("skipped: ")));

    let partial = scratch_library("partial");
    test_designs::write_library(
        &partial,
        TestDesign::ForFun,
        "GemCad 5.0\ng 96 0\ny 1 n\nI 1.54\na -41 0.6 3 n 1\na 90 1 24 n G1\na 35 0.5 3 n C1\n",
    );
    let mut report = Vec::new();
    assert_eq!(
        library_designs_from(Some(&partial), &mut report).map(names_of),
        Ok(vec![TestDesign::ForFun])
    );
    let lines = String::from_utf8(report).expect("the skip lines are UTF-8");
    assert_eq!(lines.lines().count(), LIBRARY_DESIGNS.len() - 1);
    std::fs::remove_file(&partial).expect("remove the partial library");

    let malformed = scratch_library("malformed");
    test_designs::write_library(&malformed, TestDesign::ForFun, "g 96 0\na forty 1.0 3\n");
    let error = library_designs_from(Some(&malformed), &mut Vec::new())
        .map(names_of)
        .expect_err("a design that does not parse is no skip");
    assert!(
        error.starts_with("PC 46.019 For Fun does not parse"),
        "{error}"
    );
    std::fs::remove_file(&malformed).expect("remove the malformed library");
}

/// On library designs relabeled with crown tiers `C1`..`C8`, every bare letter the
/// crown labels reach, in both cases (`"G"` is the seventh crown tier), names that crown tier and
/// never the girdle; `"girdle"` still names the girdle. Without a library it says so; the
/// same checks run in `the_crown_letter_checks_run_on_a_synthetic_design`.
#[test]
fn a_bare_crown_letter_is_not_the_girdle() {
    let designs = library_designs();
    if designs.is_empty() {
        report_no_library_design("a_bare_crown_letter_is_not_the_girdle");
        return;
    }
    let mut relabeled = 0;
    for (design, tiers) in designs {
        let checked = check_bare_crown_letters(tiers);
        if checked > 0 {
            assert!(checked >= 16, "{}: {checked} letters", design.name());
            relabeled += 1;
        }
    }
    assert!(relabeled > 0, "no library design has a crown facet");
}

/// A library design whose girdle tiers (at 85 degrees or more) are taken away, and
/// whose first tier is a scale reference, has no girdle: `"girdle"` and `"G1"` name no
/// tier, and a bare `"G"` names none the crown labels do not give it. Without a library it
/// says so; the same checks run in `the_girdle_fallback_checks_run_on_a_synthetic_design`.
#[test]
fn the_girdle_fallback_needs_a_tier_of_85_degrees() {
    let designs = library_designs();
    if designs.is_empty() {
        report_no_library_design("the_girdle_fallback_needs_a_tier_of_85_degrees");
        return;
    }
    for (_, tiers) in designs {
        check_no_girdle_fallback(tiers);
    }
}
