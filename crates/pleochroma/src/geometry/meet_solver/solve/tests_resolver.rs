//! Named constraints on their way into the solve: what a compound instruction resolves
//! to, what the constructive pass then enforces, and where a stop interrupts the resolver.
//!
//! The fixture is the box `[-1,1] x [-0.6,0.6] x [-1,1]` (girdle mast 1, table and culet
//! mast 0.6, gear 4) with one 45 degree crown facet at index 0.5, so its normal is
//! `(1/2, a, 1/2)` with `a = 1/sqrt(2)`. Through the corner `(1, 0.6, 1)` that girdle and
//! table share, its mast is `1 + 0.6 a`; the rank-1 level is `1 - 0.6 a`.

use std::{cell::Cell, f64::consts::FRAC_1_SQRT_2};

use super::{
    super::{
        ConstructiveCause, MeetConstraint, MeetTierInput, NamedFallback, SolveControl, SolveError,
        SolveStrategy, SolvedTier, SolvedTierFacts, classify_blocks,
        names::{MeetNameResolver, NamePartKind, StopPoll, TokenResolution},
    },
    context::preparation_work,
    solve_meet_points_with_facts,
};

fn tier(
    angle_deg: f64,
    indices: &[f64],
    constraint: MeetConstraint,
    names: &[&str],
) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices: indices.to_vec(),
        constraint,
        names: names.iter().map(|s| (*s).to_owned()).collect(),
        pick: None,
    }
}

/// Girdle `G1` (tier 0), table `T` (1), culet `U` (2) and the facet `X` (3) with `meet`.
fn named_box(meet: MeetConstraint) -> Vec<MeetTierInput> {
    use MeetConstraint::ScaleReference;
    vec![
        tier(90.0, &[0.0, 1.0, 2.0, 3.0], ScaleReference(1.0), &["G1"]),
        tier(0.0, &[], ScaleReference(0.6), &["T"]),
        tier(-0.0, &[], ScaleReference(0.6), &["U"]),
        tier(45.0, &[0.5], meet, &["X"]),
    ]
}

fn meet(token: &str) -> MeetConstraint {
    MeetConstraint::MeetNamed(vec![token.to_owned()])
}

fn solve(tiers: &[MeetTierInput]) -> (Vec<SolvedTier>, Vec<SolvedTierFacts>) {
    solve_meet_points_with_facts(4, tiers, &SolveControl::default()).expect("a small box")
}

fn first_touch() -> f64 {
    0.6_f64.mul_add(FRAC_1_SQRT_2, 1.0)
}

fn rank_one() -> f64 {
    0.6_f64.mul_add(-FRAC_1_SQRT_2, 1.0)
}

/// Token order and repeats, sorted unique references, spellings,
/// empty components, an exact compound name and input with nothing to resolve. Fails when
/// repeats are dropped from the parts, refs keep the token order, an empty component
/// becomes a part, or a whole compound name is split.
#[test]
fn compound_parts_keep_order_and_spelling_beside_sorted_references() {
    let mut tiers = named_box(MeetConstraint::MeetExisting);
    let resolver = MeetNameResolver::new(&tiers);
    assert_eq!(
        resolver.resolve_token("T-G1-T"),
        TokenResolution::Tiers(vec![1, 0, 1])
    );
    let tokens: Vec<String> = ["T-G1-T-G1", "-g1--T-", "at", "PCP", "X", "Zz"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let outcome = resolver.resolve_names(&tokens);
    assert_eq!(outcome.refs, [0, 1, 3]);
    assert!(!outcome.fully, "Zz is unknown");
    let parts: Vec<(&str, NamePartKind)> = outcome
        .parts
        .iter()
        .map(|part| (part.text.as_str(), part.kind))
        .collect();
    let tier_at = NamePartKind::Tier;
    assert_eq!(
        parts,
        [
            ("T", tier_at(1)),
            ("G1", tier_at(0)),
            ("T", tier_at(1)),
            ("G1", tier_at(0)),
            ("g1", tier_at(0)),
            ("T", tier_at(1)),
            ("at", NamePartKind::Prose),
            ("PCP", NamePartKind::Point),
            ("X", tier_at(3)),
            ("Zz", NamePartKind::Unknown),
        ]
    );
    for (names, fully) in [
        (vec!["G1", "at"], true),
        (vec!["G1", "Zz"], false),
        (vec!["at-corner", "PCP"], false),
        (vec![], false),
    ] {
        let names: Vec<String> = names.into_iter().map(str::to_owned).collect();
        assert_eq!(resolver.resolve_names(&names).fully, fully, "{names:?}");
    }
    assert_eq!(
        resolver.resolve_token("at-corner"),
        TokenResolution::Ignorable
    );

    tiers.push(tier(30.0, &[0.5], MeetConstraint::MeetExisting, &["T-G1"]));
    let resolver = MeetNameResolver::new(&tiers);
    let whole = resolver.resolve_names(&["T-G1".to_owned()]);
    assert_eq!(whole.parts.len(), 1);
    assert_eq!(whole.parts[0].text, "T-G1");
    assert_eq!(whole.refs, [4]);
}

/// A self reference and an unknown name beside two good ones,
/// then the same corner with both replaced. Fails when the self reference stays in the
/// dependencies (the tier then waits for itself and is released), the unknown spelling is
/// dropped, or a partly resolved list earns full credit.
#[test]
fn self_and_unknown_parts_withhold_the_credit_a_complete_list_gets() {
    let (solved, facts) = solve(&named_box(meet("G1-T-x-Zz")));
    let x = &facts[3];
    assert_eq!(solved[3].strategy, SolveStrategy::DependencyOrder);
    assert!((solved[3].mast - first_touch()).abs() < 1e-12);
    assert_eq!(x.resolved_named, [0, 1]);
    assert_eq!(x.unknown_named, ["x", "Zz"]);
    assert_eq!(x.constructive.cause, ConstructiveCause::NamedLevel);
    assert!(!x.constructive.released);
    assert_eq!(x.constructive.available_named, [0, 1]);
    assert_eq!(x.constructive.enforced_named, [0, 1]);
    assert_eq!(x.missing_named, [] as [usize; 0]);
    assert_eq!(x.final_incident_named, [0, 1]);
    assert!(!x.used_named);
    assert!(!x.final_named_complete);
    assert_eq!(x.named_fallback, None);

    let (control_solved, control) = solve(&named_box(meet("G1-T-T-G1")));
    assert_eq!(control_solved[3].mast.to_bits(), solved[3].mast.to_bits());
    assert_eq!(control[3].unknown_named, [] as [String; 0]);
    assert_eq!(control[3].resolved_named, [0, 1]);
    assert!(control[3].used_named && control[3].final_named_complete);

    let (alone, facts) = solve(&named_box(meet("X")));
    assert!((alone[3].mast - rank_one()).abs() < 1e-12);
    assert_eq!(facts[3].resolved_named, [] as [usize; 0]);
    assert_eq!(facts[3].unknown_named, ["X"]);
    assert_eq!(facts[3].constructive.cause, ConstructiveCause::RankOne);
    assert!(!facts[3].constructive.released);
    assert!(!facts[3].used_named && !facts[3].final_named_complete);
}

/// Two facets that name each other. `X` is released first with
/// `Y` missing and lands on the corner of girdle and table; `Y`, the mirrored pavilion
/// facet, then meets `X` there, so the final corner holds all of `X`'s references. Fails
/// when a released subset counts as use of all references, or final completeness is read
/// from the constructive decision.
#[test]
fn a_released_reference_is_missing_yet_the_final_corner_is_complete() {
    let mut tiers = named_box(meet("G1-T-Y"));
    tiers.push(tier(-45.0, &[0.5], meet("X"), &["Y"]));
    let (solved, facts) = solve(&tiers);
    assert!((solved[3].mast - first_touch()).abs() < 1e-12);
    assert!((solved[4].mast - rank_one()).abs() < 1e-12);
    let x = &facts[3];
    assert_eq!(x.resolved_named, [0, 1, 4]);
    assert_eq!(x.unknown_named, [] as [String; 0]);
    assert!(x.constructive.released);
    assert_eq!(x.constructive.available_named, [0, 1]);
    assert_eq!(x.constructive.enforced_named, [0, 1]);
    assert_eq!(x.missing_named, [4]);
    assert_eq!(x.named_fallback, Some(NamedFallback::RefsNotSettled));
    assert!(!x.used_named);
    assert_eq!(x.final_incident_named, [0, 1, 4]);
    assert!(x.final_named_complete);
    let y = &facts[4];
    assert_eq!(y.resolved_named, [3]);
    assert!(!y.constructive.released);
    assert_eq!(y.constructive.enforced_named, [3]);
    assert_eq!(y.missing_named, [] as [usize; 0]);
    assert!(y.used_named && y.final_named_complete);
}

/// Names on the girdle tier of the long fixture.
const GIRDLE_NAMES: usize = 1000;
/// All names of the long fixture: the girdle's and one each of `T`, `U` and `X`.
const NAMES: usize = GIRDLE_NAMES + 3;
/// Components of the long fixture's one compound.
const COMPONENTS: usize = 2000;
/// Polls before the resolver: the preflight and one per tier's normals.
const POLLS_BEFORE_NAMES: usize = 5;

/// The named box with a thousand names to index and one compound of two thousand parts.
fn long_box(meet_it: bool) -> Vec<MeetTierInput> {
    let constraint = if meet_it {
        meet(&["G1", "T"].repeat(COMPONENTS / 2).join("-"))
    } else {
        MeetConstraint::MeetExisting
    };
    let mut tiers = named_box(constraint);
    tiers[0]
        .names
        .extend((1..GIRDLE_NAMES).map(|n| format!("alias{n}")));
    tiers
}

/// Solves `tiers` with a predicate that says stop on its `at`-th call only, so a caller
/// that swallows that one answer runs on to a result. Returns the calls made.
fn solve_stopping_at(
    tiers: &[MeetTierInput],
    at: usize,
    calls: &Cell<usize>,
) -> Result<(Vec<SolvedTier>, Vec<SolvedTierFacts>), SolveError> {
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() == at
    };
    solve_meet_points_with_facts(4, tiers, &SolveControl::with_stop(&stop))
}

/// A stop inside the name index and one inside a compound, through
/// the public controlled solve. The work counter shows the phase reached (all normals
/// built; no lookup while indexing, one inside the compound). Fails when names or
/// components are not polled one by one (the solve then finishes or reaches another
/// phase) or a stop is read as an unknown name.
#[test]
fn a_stop_interrupts_indexing_and_a_long_compound_separately() {
    let tiers = long_box(true);
    let baseline = solve(&tiers);
    assert!((baseline.0[3].mast - first_touch()).abs() < 1e-12);
    assert_eq!(baseline.1[3].constructive.enforced_named, [0, 1]);
    assert!(baseline.1[3].used_named);

    let in_index = POLLS_BEFORE_NAMES + 600;
    // Past the names and the token's own poll, at the 1500th component.
    let in_compound = POLLS_BEFORE_NAMES + NAMES + 1 + 1500;
    for (at, lookups) in [(in_index, 0), (in_compound, 1)] {
        let before = preparation_work();
        let calls = Cell::new(0);
        assert_eq!(
            solve_stopping_at(&tiers, at, &calls),
            Err(SolveError::Cancelled),
            "stop at call {at}"
        );
        assert_eq!(calls.get(), at, "no work after the stop");
        assert_eq!(preparation_work(), (before.0 + 7, before.1 + lookups));
        // The same predicate has said its one stop: the retry runs to the baseline.
        let retry = solve_stopping_at(&tiers, at, &calls).expect("no second stop");
        assert_eq!(retry.1, baseline.1);
        for (a, b) in retry.0.iter().zip(&baseline.0) {
            assert_eq!(a.mast.to_bits(), b.mast.to_bits());
            assert_eq!(a.detail, b.detail);
        }
    }
}

/// A poll that counts and stops on its `stop_at`-th call.
struct CountingPoll {
    polls: Cell<usize>,
    stop_at: usize,
}

impl CountingPoll {
    const fn new(stop_at: usize) -> Self {
        Self {
            polls: Cell::new(0),
            stop_at,
        }
    }
}

impl StopPoll for CountingPoll {
    type Stop = SolveError;

    fn stop(&self) -> Option<SolveError> {
        self.polls.set(self.polls.get() + 1);
        (self.polls.get() == self.stop_at).then_some(SolveError::Cancelled)
    }
}

/// The resolver's own polls: one per indexed name, then one per
/// token and one per component. Fails when a loop polls less often than per item.
#[test]
fn the_resolver_polls_once_per_name_and_once_per_component() {
    let tiers = long_box(true);
    let blocks = classify_blocks(&tiers);
    let all = CountingPoll::new(usize::MAX);
    let Ok(resolver) = MeetNameResolver::with_blocks(&tiers, &blocks, &all) else {
        panic!("this poll never stops");
    };
    assert_eq!(all.polls.get(), NAMES);
    let early = CountingPoll::new(600);
    assert!(MeetNameResolver::with_blocks(&tiers, &blocks, &early).is_err());
    assert_eq!(early.polls.get(), 600);

    let MeetConstraint::MeetNamed(names) = &tiers[3].constraint else {
        panic!("the fixture names its corner");
    };
    let all = CountingPoll::new(usize::MAX);
    let outcome = resolver
        .resolve_names_with(names, &all)
        .expect("this poll never stops");
    assert_eq!(all.polls.get(), 1 + COMPONENTS);
    assert_eq!(outcome.parts.len(), COMPONENTS);
    // The token's poll, two components visited, stopped before the third.
    let third = CountingPoll::new(4);
    assert_eq!(
        resolver.resolve_names_with(names, &third),
        Err(SolveError::Cancelled)
    );
    assert_eq!(third.polls.get(), 4);
}

/// Without a named tier no resolver work happens: no lookup, and a
/// thousand names cost the same number of polls as one. Fails when the index is built for
/// an all-unnamed design.
#[test]
fn an_unnamed_design_does_no_resolver_work() {
    let count = |tiers: &[MeetTierInput]| {
        let calls = Cell::new(0);
        solve_stopping_at(tiers, usize::MAX, &calls).expect("never stops");
        calls.get()
    };
    let before = preparation_work();
    let many = count(&long_box(false));
    let one = count(&named_box(MeetConstraint::MeetExisting));
    assert_eq!(many, one);
    assert_eq!(preparation_work().1, before.1);
}
