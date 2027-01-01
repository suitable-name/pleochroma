//! The windowing flags against the hover text, the facet labels, and the mechanisms of the
//! facet map's cheaper build (one shared string per tier, one meet resolver per design).

use super::{
    tests::{map_of, standard_round_brilliant_design},
    *,
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveStrategy, SolvedTier};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec};
use std::collections::BTreeSet;

const DIAMOND: f64 = 2.42;
const WINDOWS: &str = "below the critical angle (windows)";

/// A flag and the hover text of a facet say the same thing: a facet is flagged exactly when
/// its text names a margin below the critical angle, for every refractive index, valid or not.
///
/// Fails when the flag and the text read different conditions: an invalid index would
/// flag every pavilion facet while its text names no margin.
#[test]
fn a_facet_is_flagged_exactly_when_its_text_says_windows() {
    let mut design = standard_round_brilliant_design();
    // 20 degrees is below diamond's critical angle of 24.4.
    design.tiers[5].angle_deg = -20.0;
    let solved = design.solve().expect("every tier is pinned");
    let map = map_of(&design, &solved);

    let mut flagged_at_diamond = 0;
    for n in [DIAMOND, 1.54, 1.0, 0.5, f64::NAN, f64::INFINITY] {
        let flags = map.overlay_flags(&design, n, None);
        assert_eq!(flags.flagged.len(), map.facet_count());
        for (id, &flagged) in flags.flagged.iter().enumerate() {
            let says_windows = map.hover_text(id, n).contains(WINDOWS);
            assert_eq!(flagged, says_windows, "n = {n}, facet {id}");
            if n == DIAMOND && flagged {
                flagged_at_diamond += 1;
            }
        }
    }
    assert_eq!(
        flagged_at_diamond,
        design.tiers[5].indices.len(),
        "the 20 degree pavilion tier windows in diamond, nothing else does"
    );
}

/// An invalid refractive index flags no facet at all.
#[test]
fn an_invalid_refractive_index_flags_nothing() {
    let design = standard_round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let map = map_of(&design, &solved);
    for n in [f64::NAN, 1.0, 0.5, f64::INFINITY] {
        let flags = map.overlay_flags(&design, n, None);
        assert!(
            flags.flagged.iter().all(|&flagged| !flagged),
            "n = {n}: {:?}",
            flags.flagged
        );
    }
}

/// `facet_label` follows its doc: the tier's code alone for the table, the culet and a tier
/// with one facet, `"<code> <tooth>"` for a tier with several, and `""` for a preform plane,
/// a facet id past the end.
#[test]
fn the_label_of_a_facet_is_the_code_alone_unless_the_tier_has_several() {
    let mut design = standard_round_brilliant_design();
    design.tiers[2].indices = vec![12.0, 36.0];
    design.tiers[3].indices = vec![24.0];
    let solved = design.solve().expect("every tier is pinned");
    let map = map_of(&design, &solved);
    let codes = design.tier_codes().flat;

    let table = map.facets_of_tier(0)[0] as usize;
    assert_ne!(codes[0].code.len(), 0);
    assert_eq!(map.facet_label(table), codes[0].code);

    let single = map.facets_of_tier(3)[0] as usize;
    assert_eq!(
        map.facet_label(single),
        codes[3].code,
        "one index: no tooth"
    );

    let pair = map.facets_of_tier(2);
    assert_eq!(pair.len(), 2);
    assert_eq!(
        map.facet_label(pair[0] as usize),
        format!("{} 12", codes[2].code)
    );
    assert_eq!(
        map.facet_label(pair[1] as usize),
        format!("{} 36", codes[2].code)
    );

    assert_eq!(map.facet_label(0), "", "a preform plane has no label");
    assert_eq!(map.facet_label(map.facet_count() + 3), "");
}

/// The facets of one tier share the tier's strings (one allocation per tier, not one per
/// facet), and a facet of another tier does not.
///
/// Fails when every facet clones its own copy of the name and the display name.
#[test]
fn the_facets_of_a_tier_share_one_name_allocation() {
    let design = standard_round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let map = map_of(&design, &solved);

    let main = map.facets_of_tier(2);
    assert!(main.len() >= 2);
    let (a, b) = (&map.facets[main[0] as usize], &map.facets[main[1] as usize]);
    assert!(Arc::ptr_eq(&a.name, &b.name), "name");
    assert!(
        Arc::ptr_eq(&a.display_name, &b.display_name),
        "display name"
    );

    let other = &map.facets[map.facets_of_tier(5)[0] as usize];
    assert!(!Arc::ptr_eq(&a.name, &other.name));
}

/// `all_facet_meets` builds ONE name resolver for the whole design; asking for the meets of
/// every tier one by one builds one per tier. The facet map's `meeting_facet_pairs` reads the
/// first. Counted on this thread only, so parallel tests cannot disturb the reading.
///
/// Fails when `all_facet_meets` (or `meeting_facet_pairs`) builds a resolver per tier.
#[test]
fn all_facet_meets_builds_one_resolver_for_the_whole_design() {
    use pleochroma::geometry::meet_solver::MeetNameResolver;

    let design = standard_round_brilliant_design();
    let tiers = design.tiers.len();
    assert!(tiers > 2);

    let before = MeetNameResolver::built_on_this_thread();
    let every = design.all_facet_meets();
    assert_eq!(MeetNameResolver::built_on_this_thread() - before, 1);
    assert_eq!(every.len(), tiers);

    let before = MeetNameResolver::built_on_this_thread();
    for tier in 0..tiers {
        let _ = design.facet_meets(tier);
    }
    assert_eq!(MeetNameResolver::built_on_this_thread() - before, tiers);

    let solved = design.solve().expect("every tier is pinned");
    let map = map_of(&design, &solved);
    let before = MeetNameResolver::built_on_this_thread();
    let _ = map.meeting_facet_pairs(&design);
    assert_eq!(
        MeetNameResolver::built_on_this_thread() - before,
        1,
        "one resolver for the design, not one per tier"
    );
}

/// Two tiers with the same angle, mast and index that differ only by a cheater offset are two
/// planes, so the facet map shows both tiers (each with one facet, the second at its turned
/// azimuth). The old dedup ran before the turn and the second tier had no facet.
#[test]
fn the_map_shows_both_tiers_that_differ_only_by_a_cheater_offset() {
    let tier = |name: &str| ConstraintTier {
        angle_deg: 45.0,
        name: name.to_string(),
        indices: vec![24.0],
        constraint: MeetConstraint::ScaleReference(0.8),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        standard_round_brilliant_design().meta,
        vec![tier("A"), tier("B")],
    );
    design.cheater_offsets_deg.insert(1, 1.0);
    let solved = design.solve().expect("both tiers are pinned");
    let map = map_of(&design, &solved);
    assert_eq!(map.facets_of_tier(0).len(), 1);
    assert_eq!(map.facets_of_tier(1).len(), 1);
    let (a, b) = (
        map.facets_of_tier(0)[0] as usize,
        map.facets_of_tier(1)[0] as usize,
    );
    assert_eq!(map.cheater_offset_deg(a).to_bits(), 0.0_f64.to_bits());
    assert_eq!(map.cheater_offset_deg(b).to_bits(), 1.0_f64.to_bits());
    let (na, nb) = (
        map.facet_normal(a).expect("a cut"),
        map.facet_normal(b).expect("a cut"),
    );
    assert!((na - nb).length() > 0.005);
}

/// `meeting_facet_pairs` is what the per-tier `facet_meets` loop gives, on a design whose
/// tiers name each other (`MeetNamed`), so it does not depend on the design library.
#[test]
fn meeting_facet_pairs_match_the_per_tier_loop_on_named_tiers() {
    let mut design = standard_round_brilliant_design();
    let named = |names: &[&str]| {
        MeetConstraint::MeetNamed(names.iter().map(|name| (*name).to_string()).collect())
    };
    design.tiers[1].constraint = named(&["Table"]);
    design.tiers[2].constraint = named(&["Star"]);
    design.tiers[5].constraint = named(&["Girdle"]);
    // `facet_meets` reads names, not masts: a fixed mast per tier stands in for a solve.
    let solved: Vec<SolvedTier> = design
        .tiers
        .iter()
        .map(|_| SolvedTier {
            mast: 1.0,
            strategy: SolveStrategy::ScaleReference,
            detail: String::new(),
        })
        .collect();
    let map = map_of(&design, &solved);

    let every = design.all_facet_meets();
    assert_eq!(every.len(), design.tiers.len());
    let mut reference: BTreeSet<(u32, u32)> = BTreeSet::new();
    for (tier, listed) in every.iter().enumerate() {
        let partners = design.facet_meets(tier).unwrap_or_default();
        assert_eq!(listed, &partners, "tier {tier}");
        for partner in partners {
            if partner == tier {
                continue;
            }
            for &a in map.facets_of_tier(tier) {
                for &b in map.facets_of_tier(partner) {
                    reference.insert((a.min(b), a.max(b)));
                }
            }
        }
    }
    assert!(!reference.is_empty(), "the named tiers do meet");
    assert_eq!(
        map.meeting_facet_pairs(&design),
        reference.into_iter().collect::<Vec<_>>()
    );
}
