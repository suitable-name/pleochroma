//! Alias precedence, girdle and flat references, and the words that name no tier, on
//! synthetic designs whose every expected target is written out by hand.

use super::{tests::tier, *};

/// The kinds the resolver gives the parts of one token.
fn kinds(resolver: &MeetNameResolver<'_>, token: &str) -> Vec<NamePartKind> {
    resolver
        .resolve_names(&[token.to_owned()])
        .parts
        .into_iter()
        .map(|part| part.kind)
        .collect()
}

/// Asserts that `token` is one part naming `target`, or one unknown part for `None`.
fn assert_target(resolver: &MeetNameResolver<'_>, token: &str, target: Option<usize>) {
    let (resolution, kind) = target
        .map_or((TokenResolution::Unresolved, NamePartKind::Unknown), |i| {
            (TokenResolution::Tiers(vec![i]), NamePartKind::Tier(i))
        });
    assert_eq!(resolver.resolve_token(token), resolution, "{token:?}");
    assert_eq!(kinds(resolver, token), [kind], "{token:?}");
}

/// Twenty tiers, each the only answer to some token. Index 8 is the unnamed girdle.
fn alias_design() -> Vec<MeetTierInput> {
    let rows: [(f64, &[&str]); 20] = [
        (-43.0, &["Dup"]),
        (-44.0, &["Dup"]),
        (30.0, &["MIX"]),
        (31.0, &["mix"]),
        (32.0, &["1-2"]),
        (-41.0, &["1"]),
        (-42.0, &["2"]),
        (33.0, &["apex", "culet", "g"]),
        (90.0, &[]),
        (45.0, &["9"]),
        (-45.0, &["9"]),
        (35.0, &["P3"]),
        (-46.0, &["PF3"]),
        (-47.0, &["PF4"]),
        (-48.0, &["P4"]),
        (36.0, &["Star"]),
        (37.0, &["x"]),
        (38.0, &["\u{c9}toile"]),
        (39.0, &["C5"]),
        (-39.0, &["C6"]),
    ];
    rows.iter()
        .map(|&(angle, names)| tier(angle, &[8.0], names))
        .collect()
}

/// The alias rules in their order, with a decoy wherever a wrong
/// order or a missing side check would pick another tier. Fails when insertion priority is
/// reversed (`Dup` gives 1), a literal hyphenated name is split (`1-2` gives 5 and 6), a
/// side check is dropped (`C1` gives 5, `F` gives 19) or `PFn` is read before `Pn` (`4`
/// gives 13).
#[test]
fn aliases_follow_the_rule_order_and_the_stated_side() {
    let tiers = alias_design();
    let r = MeetNameResolver::new(&tiers);
    let table: [(&str, Option<usize>); 57] = [
        // Exact first, then the first ASCII-folded match.
        ("Dup", Some(0)),
        ("dUP", Some(0)),
        ("MIX", Some(2)),
        ("mix", Some(3)),
        ("Mix", Some(2)),
        // A literal hyphenated name is one tier.
        ("1-2", Some(4)),
        // Names that read like reserved words win over those words.
        ("apex", Some(7)),
        ("APEX", Some(7)),
        ("culet", Some(7)),
        ("CuLeT", Some(7)),
        ("g", Some(7)),
        ("G", Some(7)),
        // Girdle words that no tier bears.
        ("girdle", Some(8)),
        ("GIRDLE", Some(8)),
        ("G2", Some(8)),
        ("gx", None),
        // Side prefixes take the tier of their side only.
        ("P1", Some(5)),
        ("p2", Some(6)),
        ("C1", None),
        ("9", Some(9)),
        ("P9", Some(10)),
        ("C9", Some(9)),
        // Bare numbers: an exact name, else the pavilion's `Pn` before its `PFn`.
        ("1", Some(5)),
        ("P3", Some(11)),
        ("3", Some(12)),
        ("4", Some(14)),
        // Plurals, only above two letters.
        ("Stars", Some(15)),
        ("STARS", Some(15)),
        ("x", Some(16)),
        ("X", Some(16)),
        ("xs", None),
        // Only ASCII folds.
        ("\u{c9}toile", Some(17)),
        ("\u{c9}TOILE", Some(17)),
        ("\u{c9}toiles", Some(17)),
        ("\u{e9}toile", None),
        ("\u{c9}toil", None),
        // Bare letters label crown tiers only.
        ("E", Some(18)),
        ("e", Some(18)),
        ("F", None),
        ("f", None),
        // Near misses.
        ("", None),
        (" ", None),
        ("P", None),
        ("C", None),
        ("Z", None),
        ("-", None),
        ("--", None),
        ("1.", None),
        ("P1.", None),
        ("1,2", None),
        ("\u{e9}", None),
        ("\u{ff11}", None),
        ("apex.", None),
        ("girdle2", None),
        ("Sta", None),
        ("P10", None),
        ("10", None),
    ];
    for (token, target) in table {
        assert_target(&r, token, target);
    }
    assert_eq!(r.resolve_token("2-1"), TokenResolution::Tiers(vec![6, 5]));
    assert_eq!(r.resolve_token("1-2-"), TokenResolution::Tiers(vec![5, 6]));
}

/// A name borne on both sides of the girdle. Fails when the side
/// is checked on the first bearer only: `P1`, `2` and `A` then name no tier although a tier
/// of the asked side bears the name.
#[test]
fn a_side_rule_finds_the_tier_of_its_side_behind_a_namesake() {
    let tiers = vec![
        tier(40.0, &[8.0], &["1"]),
        tier(-40.0, &[8.0], &["1"]),
        tier(41.0, &[8.0], &["P2"]),
        tier(-41.0, &[8.0], &["p2"]),
        tier(-42.0, &[8.0], &["C1"]),
        tier(42.0, &[8.0], &["c1"]),
    ];
    let r = MeetNameResolver::new(&tiers);
    assert_target(&r, "P1", Some(1));
    assert_target(&r, "C1", Some(4));
    assert_target(&r, "2", Some(3));
    assert_target(&r, "A", Some(5));
}

/// An unnamed girdle at index 0 and crown tiers `C1`..`C8` at indices 1 to 8.
fn crown_labels() -> Vec<MeetTierInput> {
    let mut tiers = vec![tier(90.0, &[8.0], &[])];
    for k in 1..=8u8 {
        tiers.push(tier(20.0 + f64::from(k), &[16.0], &[&format!("C{k}")]));
    }
    tiers
}

/// `G` is the seventh crown label where there is one, else the
/// girdle, and an explicit tier `G` beats both. Fails when the girdle wins over `C7`.
#[test]
fn the_letter_g_is_c7_before_it_is_the_girdle() {
    let mut tiers = crown_labels();
    let r = MeetNameResolver::new(&tiers);
    assert_target(&r, "G", Some(7));
    assert_target(&r, "g", Some(7));
    assert_target(&r, "G2", Some(0));
    assert_target(&r, "G7", Some(0));
    assert_target(&r, "girdle", Some(0));

    tiers[7].names.clear();
    let r = MeetNameResolver::new(&tiers);
    assert_target(&r, "G", Some(0));
    assert_target(&r, "g", Some(0));

    // No girdle: `C7` still takes the letter, the girdle words name nothing.
    let mut no_girdle = crown_labels();
    no_girdle.remove(0);
    let r = MeetNameResolver::new(&no_girdle);
    assert_target(&r, "G", Some(6));
    assert_target(&r, "girdle", None);
    assert_target(&r, "G2", None);

    let mut named = crown_labels();
    named.push(tier(50.0, &[8.0], &["G"]));
    let r = MeetNameResolver::new(&named);
    assert_target(&r, "G", Some(9));
    assert_target(&r, "g", Some(9));
}

/// The girdle is the first tier at 85 degrees or more, on either
/// side. Fails when the condition is strict (`85.0` then falls through to the 90 degree
/// tier) or ignores the sign.
#[test]
fn the_first_tier_at_85_degrees_is_the_girdle() {
    for sign in [1.0_f64, -1.0] {
        for (angle, target) in [(84.999_999, 1), (85.0, 0), (85.000_001, 0)] {
            let tiers = vec![tier(sign * angle, &[8.0], &[]), tier(90.0, &[16.0], &[])];
            let r = MeetNameResolver::new(&tiers);
            for token in ["girdle", "G", "g2"] {
                assert_target(&r, token, Some(target));
            }
        }
        let below = vec![tier(sign * 84.999_999, &[8.0], &[])];
        let r = MeetNameResolver::new(&below);
        for token in ["girdle", "G", "g2"] {
            assert_target(&r, token, None);
        }
    }
}

/// `table` and `culet` name an explicit flat tier of their side
/// with at most one index. Without one, `table` is unknown and `culet` is the pavilion's
/// point. Fails when a missing culet counts as unknown.
#[test]
fn table_and_culet_need_an_explicit_flat_tier_of_their_side() {
    let sides = [tier(40.0, &[8.0], &["C1"]), tier(-41.0, &[8.0], &["P1"])];
    for flat_indices in [&[][..], &[8.0][..]] {
        let mut tiers = sides.to_vec();
        tiers.push(tier(0.0, flat_indices, &["T"]));
        tiers.push(tier(-0.0, flat_indices, &["U"]));
        let r = MeetNameResolver::new(&tiers);
        assert_target(&r, "table", Some(2));
        assert_target(&r, "culet", Some(3));
    }
    for extra in [
        Vec::new(),
        vec![
            tier(0.0, &[8.0, 16.0], &["T"]),
            tier(-0.0, &[8.0, 16.0], &["U"]),
        ],
    ] {
        let mut tiers = sides.to_vec();
        tiers.extend(extra);
        let r = MeetNameResolver::new(&tiers);
        assert_target(&r, "table", None);
        assert_eq!(kinds(&r, "culet"), [NamePartKind::Point]);
        assert_eq!(r.resolve_token("culet"), TokenResolution::Ignorable);
    }
    // A flat table alone is no culet.
    let mut tiers = sides.to_vec();
    tiers.push(tier(0.0, &[], &["T"]));
    let r = MeetNameResolver::new(&tiers);
    assert_target(&r, "table", Some(2));
    assert_eq!(kinds(&r, "culet"), [NamePartKind::Point]);
}

/// Every word that names no tier, sorted by hand into points and
/// prose, in both cases; an unknown word beside them; and a tier named like a word. Fails
/// when a word changes its kind or a list entry has no expectation here.
#[test]
fn every_ignorable_word_is_a_point_or_prose() {
    let points = [
        "apex",
        "center",
        "centerpoint",
        "cp",
        "gmp",
        "keel",
        "mp",
        "pcp",
        "point",
        "points",
        "tcp",
        "tip",
    ];
    let prose = [
        "all", "and", "at", "between", "corner", "corners", "cut", "edge", "facet", "facets",
        "form", "frosted", "index", "leave", "level", "line", "lines", "meet", "note", "of", "on",
        "or", "preform", "see", "the", "to", "top", "with",
    ];
    assert_eq!(points.len() + prose.len(), IGNORABLE_MEET_WORDS.len());
    let tiers = vec![tier(40.0, &[8.0], &["C9"])];
    let r = MeetNameResolver::new(&tiers);
    for (words, kind) in [
        (&points[..], NamePartKind::Point),
        (&prose[..], NamePartKind::Prose),
    ] {
        for word in words {
            assert!(IGNORABLE_MEET_WORDS.contains(word), "{word}");
            for token in [(*word).to_owned(), word.to_ascii_uppercase()] {
                assert_eq!(kinds(&r, &token), [kind], "{token}");
                assert_eq!(r.resolve_token(&token), TokenResolution::Ignorable);
            }
        }
    }
    assert_target(&r, "zzz", None);
    let shadow = vec![tier(40.0, &[8.0], &["Apex"]), tier(41.0, &[8.0], &["at"])];
    let r = MeetNameResolver::new(&shadow);
    assert_target(&r, "apex", Some(0));
    assert_target(&r, "AT", Some(1));
}
