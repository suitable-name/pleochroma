//! Tests of the stone gate for a flat ring on or inside the girdle band.

use super::*;
use pleochroma_cut_core::design::is_horizontal_angle;

/// `analysis` with its only flat ring a pavilion-side culet at `height`.
fn with_culet(mut analysis: StoneAnalysis, height: f64) -> StoneAnalysis {
    analysis.flats = vec![FlatRing {
        tier_index: 1,
        side: FacetSide::Pavilion,
        area: 1.0,
        height,
    }];
    analysis
}

#[test]
fn a_flat_on_the_edge_of_the_girdle_band_is_not_off_the_girdle() {
    let design = two_tier_design();
    let mut original = good_analysis();
    original.flats[0].height = 0.02;
    let mut candidate = good_analysis();
    candidate.flats[0].height = 0.02;
    assert_eq!(judge(&design, &original, &Ok(candidate)), Vec::new());
}

#[test]
fn a_culet_that_rises_into_the_girdle_band_is_reported_and_one_on_its_edge_is_not() {
    let design = two_tier_design();
    let original = with_culet(good_analysis(), -0.01);
    let on_edge = with_culet(good_analysis(), -0.01);
    assert_eq!(judge(&design, &original, &Ok(on_edge)), Vec::new());
    let raised = with_culet(good_analysis(), 0.005);
    let reasons = judge(&design, &original, &Ok(raised));
    assert_eq!(
        reasons,
        vec![InvalidReason::FlatOffGirdle {
            tier_index: 1,
            tier_id: Some(design.tier_ids[1]),
            side: FacetSide::Pavilion
        }]
    );
    assert_eq!(
        reasons[0].message(),
        "The culet would sit above the bottom of the girdle."
    );
}

#[test]
fn a_flat_already_inside_the_band_is_not_blamed_again() {
    let design = two_tier_design();
    let mut original = good_analysis();
    original.flats[0].height = 0.0;
    let mut same = good_analysis();
    same.flats[0].height = 0.0;
    assert_eq!(judge(&design, &original, &Ok(same)), Vec::new());
    let mut deeper = good_analysis();
    deeper.flats[0].height = -0.005;
    assert_eq!(
        judge(&design, &original, &Ok(deeper)),
        vec![InvalidReason::FlatOffGirdle {
            tier_index: 0,
            tier_id: Some(design.tier_ids[0]),
            side: FacetSide::Crown
        }]
    );
}

#[test]
fn an_unchanged_flat_backed_stone_passes_the_stone_gate() {
    let mut design = brilliant();
    design
        .tiers
        .retain(|tier| tier.angle_deg >= 0.0 || is_horizontal_angle(tier.angle_deg));
    let original = analyze(&design, false).expect("closes");
    assert!(
        original
            .flats
            .iter()
            .any(|flat| flat.side == FacetSide::Pavilion),
        "the premise: the culet is bounded by the girdle walls: {:?}",
        original.flats
    );
    let candidate = analyze(&design, false);
    assert_eq!(judge_stone(&design, &original, &candidate), Vec::new());
}
