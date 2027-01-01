//! Imported designs whose meets are opened by the file's own quantisation.
//!
//! `GemCad` 4.x writes masts with five decimals, so a meet of four facets with different masts
//! misses by up to half a quantum (`5e-6`), a few millionths of the stone. The meets are
//! identified at `3e-4` of the stone; the design's own miss is recorded as the junction's
//! slack, which a candidate need not close.
//!
//! The standard brilliant template is no miniature of such a file (its masts are two-decimal
//! constants and its meets are not concurrent to begin with), so the miniature is the
//! octahedron with its crown masts written the way a five-decimal file rounds them.

use super::*;
use pleochroma::geometry::meet_solver::SolveControl;

/// The reproduction bar, as a fraction of the stone.
const BAR: f64 = 2e-6;

/// The octahedron with three of its four crown facets' masts off by quantisation-sized amounts
/// (at most half a five-decimal quantum): the apexes they meet are four-plane meets that now
/// miss by a few millionths of the stone.
pub(in crate::meet_preservation) fn quantised_octahedron() -> Design {
    let mut design = octahedron();
    for (name, miss) in [("C1", 4e-6), ("C2", -3e-6), ("C3", 2e-6)] {
        let tier = design
            .tiers
            .iter_mut()
            .find(|tier| tier.name == name)
            .expect("the crown tier exists");
        let MeetConstraint::ScaleReference(mast) = &mut tier.constraint else {
            unreachable!("the octahedron is pinned")
        };
        *mast += miss;
    }
    design
}

#[test]
fn a_quantised_import_captures_and_validates_unchanged() {
    let exact = MeetPreservationBaseline::capture(&octahedron()).expect("the exact octahedron");
    let design = quantised_octahedron();
    let baseline = MeetPreservationBaseline::capture(&design).expect("a quantised import captures");
    // The meets are identified, not split into micro-junctions joined by micro-edges.
    assert_eq!(baseline.structure(), exact.structure());
    // The quantisation is real (beyond the reproduction bar) and recorded, within the radius.
    assert!(baseline.max_slack() > BAR, "{}", baseline.max_slack());
    assert!(baseline.max_slack() <= baseline.identify_radius());
    let facts = baseline
        .validate(&design, PreservationPolicy::RETARGET)
        .expect("an unchanged import keeps its own meets");
    assert_eq!(facts.added_meets, 0);
    // The repair aims at the design's own miss, not at a closure it never had.
    let residuals = baseline
        .residuals(&design, &SolveControl::default())
        .expect("the residuals of the original");
    assert!(residuals.iter().all(|r| r.abs() <= BAR), "{residuals:?}");
}

#[test]
fn a_damaged_near_meet_is_still_refused() {
    let design = quantised_octahedron();
    let baseline = MeetPreservationBaseline::capture(&design).expect("a quantised import captures");
    let shift = 10.0 * baseline.max_slack() * baseline.scale();
    let mut damaged = design;
    let tier = damaged
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "C1")
        .expect("the crown tier exists");
    let MeetConstraint::ScaleReference(mast) = &mut tier.constraint else {
        unreachable!("the octahedron is pinned")
    };
    *mast += shift;
    // Far below any shape bound: only the meet itself can refuse it.
    assert!(shift / baseline.scale() < 1e-3);
    let error = baseline
        .validate(&damaged, PreservationPolicy::RETARGET)
        .expect_err("a meet opened ten times its own slack is damaged");
    assert!(
        ["detached_junction", "lost_facet", "collapsed_edge"].contains(&error.kind()),
        "{error}"
    );
}

/// A junction with a miss of its own is accepted up to that miss plus the reproduction
/// bar, so a stretched or turned quantised import is not refused as a detached junction.
#[test]
fn a_changed_quantised_import_keeps_its_own_miss_and_is_accepted() {
    let design = quantised_octahedron();
    let baseline = MeetPreservationBaseline::capture(&design).expect("a quantised import captures");
    // An affine stretch widens every plane's miss at the apexes by a few percent: the
    // candidate keeps the design's own miss to within the reproduction bar.
    for axial in [1.04, 1.2] {
        baseline
            .validate(&stretch(&design, axial), PreservationPolicy::OPTIMIZE)
            .unwrap_or_else(|error| panic!("a stretch by {axial} keeps the meets: {error}"));
    }
    // A turn about the girdle outline, as a Retarget asks for.
    baseline
        .validate(&crown_turned(&design, 2.0), PreservationPolicy::RETARGET)
        .expect("a turned quantised import keeps its meets");
}

/// The census reads how far a stone is from keeping a design's meets at the design's own
/// junctions, whether or not the gate accepts the stone.
#[test]
fn the_misses_of_a_stone_are_read_at_the_original_meets() {
    let exact_design = octahedron();
    let exact = MeetPreservationBaseline::capture(&exact_design).expect("the exact octahedron");
    let meets = exact.structure().junctions;

    let itself = exact
        .meet_misses(&exact_design)
        .expect("the original is measured");
    assert!(itself.open <= BAR && itself.cut_away <= BAR, "{itself:?}");
    assert_eq!((itself.meets_missed, itself.meets), (0, meets));

    // The quantised copy opens the apexes by a few millionths: more than the bar, far less
    // than the identification radius.
    let quantised = quantised_octahedron();
    let opened = exact
        .meet_misses(&quantised)
        .expect("the quantised copy is measured");
    assert!(opened.open > BAR && opened.open < 5e-5, "{opened:?}");
    assert!(opened.meets_missed > 0, "{opened:?}");
    assert_eq!(opened.meets, meets);

    // Against its own capture the same stone misses no meet: the miss is its own.
    let own = MeetPreservationBaseline::capture(&quantised).expect("a quantised import captures");
    let kept = own.meet_misses(&quantised).expect("the import is measured");
    assert_eq!(kept.meets_missed, 0, "{kept:?}");

    // Ten times its own miss is read as that, by the measurement as by the gate.
    let shift = 10.0 * own.max_slack() * own.scale();
    let mut damaged = quantised;
    let tier = damaged
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "C1")
        .expect("the crown tier exists");
    let MeetConstraint::ScaleReference(mast) = &mut tier.constraint else {
        unreachable!("the octahedron is pinned")
    };
    *mast += shift;
    let worse = own
        .meet_misses(&damaged)
        .expect("the damaged stone is measured");
    assert!(worse.meets_missed > 0, "{worse:?}");
    assert!(worse.open > kept.open, "{worse:?} against {kept:?}");
}

/// The census asks the gate's own topology checks what they object to in a stone, and reads
/// the shortest edge of the design's network in it.
#[test]
fn the_gate_names_the_check_a_stone_fails() {
    let exact_design = octahedron();
    let exact = MeetPreservationBaseline::capture(&exact_design).expect("the exact octahedron");
    // Every edge of the octahedron is one length, seven tenths of its extent.
    let edge = exact.shortest_edge();
    assert!(edge > 0.5 && edge < 1.0, "{edge}");

    let itself = exact
        .gate_objection(&exact_design)
        .expect("the original is read");
    assert_eq!(itself.check, GateCheck::Passes, "{itself:?}");
    assert_eq!((itself.junction_excess, itself.facet_corners), (None, None));
    assert!((itself.shortest_edge - edge).abs() < 1e-9, "{itself:?}");

    // The quantised copy opens the apexes by a few millionths. To the exact capture, whose
    // junctions have no miss of their own, no junction of the copy carries the planes of such
    // an apex within the bar: the nearest is past it by a few millionths.
    let quantised = quantised_octahedron();
    let opened = exact
        .gate_objection(&quantised)
        .expect("the quantised copy is read");
    assert_eq!(opened.check, GateCheck::JunctionUnmatched, "{opened:?}");
    let excess = opened
        .junction_excess
        .expect("a junction check has its excess");
    assert!(excess > 0.0 && excess < 5e-5, "{opened:?}");
    let cut = opened.junction_cut.expect("and how far it is cut away");
    assert!(cut.abs() < 5e-5, "{opened:?}");
    let slack = opened.junction_slack.expect("and the junction's own miss");
    assert!(slack <= BAR, "{opened:?}");
    assert!((opened.shortest_edge - edge).abs() < 1e-4, "{opened:?}");

    // Against its own capture the copy passes every topology check.
    let own = MeetPreservationBaseline::capture(&quantised).expect("a quantised import captures");
    let kept = own.gate_objection(&quantised).expect("the import is read");
    assert_eq!(kept.check, GateCheck::Passes, "{kept:?}");
    assert_eq!(GateCheck::FacetGone.word(), "facet_gone");
}

/// For an experiment the census captures at another identification radius: a meet the file
/// leaves open by more than the product's radius is then one junction again. The radius ends
/// with the experiment.
#[test]
fn a_wider_radius_reads_a_meet_that_is_open_as_one_junction() {
    let exact = MeetPreservationBaseline::capture(&octahedron()).expect("the exact octahedron");
    // One crown facet two thousandths of a design unit shallower: the apex it belongs to
    // becomes two corners a short edge apart, over a thousandth of the stone, which is more
    // than three times the product's radius.
    let mut open = octahedron();
    let tier = open
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "C2")
        .expect("the crown tier exists");
    let MeetConstraint::ScaleReference(mast) = &mut tier.constraint else {
        unreachable!("the octahedron is pinned")
    };
    *mast += 2e-3;

    let wide = MeetPreservationBaseline::with_identify_radius(1e-2, || {
        MeetPreservationBaseline::capture(&open)
    })
    .expect("the open design is captured at the wider radius");
    assert_eq!(wide.structure(), exact.structure());
    let radius = wide.identify_radius();
    assert!((radius - 1e-2).abs() < 1e-12, "{radius}");
    let miss = wide.max_slack();
    assert!(miss > IDENTIFY_FRACTION && miss < 1e-2, "{miss}");

    // Afterwards the thread captures at the product's radius again, which tells the two
    // corners apart.
    let again = MeetPreservationBaseline::capture(&octahedron()).expect("the exact octahedron");
    assert!((again.identify_radius() - IDENTIFY_FRACTION).abs() < 1e-12);
    if let Ok(plain) = MeetPreservationBaseline::capture(&open) {
        let corners = plain.structure().junctions;
        assert!(corners > exact.structure().junctions, "{corners}");
    }
}

#[test]
fn exact_designs_keep_their_residual_bar() {
    let design = octahedron();
    let baseline = MeetPreservationBaseline::capture(&design).expect("the exact octahedron");
    assert!(baseline.max_slack() <= BAR, "{}", baseline.max_slack());
    let facts = baseline
        .validate(&design, PreservationPolicy::RETARGET)
        .expect("an unchanged design keeps its meets");
    assert!(facts.max_normalized_residual <= BAR);
}
