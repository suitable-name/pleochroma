//! The answers for a finish chosen for one facet, and the sentences of the refusals.

use super::{super::*, session_with_one_tier};

#[test]
fn a_finish_for_a_facet_that_is_gone_is_refused_with_its_reason() {
    let design = session_with_one_tier(&[0.0, 12.1, 24.0]).design;
    let refused = |tier: usize, shown: f32, option: i32| {
        tier_with_shown_facet_option(&design, tier, shown, option)
    };
    assert_eq!(refused(0, 13.0, 5), Err(FacetFinishRefusal::FacetGone));
    assert_eq!(refused(1, 24.0, 5), Err(FacetFinishRefusal::FacetGone));
    assert_eq!(
        refused(0, f32::INFINITY, 5),
        Err(FacetFinishRefusal::FacetGone)
    );
    assert_eq!(refused(0, 24.0, 999), Err(FacetFinishRefusal::NotAFinish));
    assert_eq!(refused(0, 24.0, -1), Err(FacetFinishRefusal::NotAFinish));

    let expected = tier_with_facet_option(None, 24.0, 5, 96.0).expect("an entry of the list");
    assert_eq!(refused(0, 24.0, 5), Ok(expected));
    let surface = refused(0, 12.1, 5)
        .expect("the stored tooth")
        .expect("a finish was set");
    assert_eq!(surface.facets.len(), 1);
    assert_eq!(surface.facets[0].0.to_bits(), 12.1_f64.to_bits());
    assert_eq!(refused(0, 24.0, 0), Ok(None));

    let twice = session_with_one_tier(&[24.0, 24.0]).design;
    assert_eq!(
        tier_with_shown_facet_option(&twice, 0, 24.0, 5),
        Err(FacetFinishRefusal::FacetGone)
    );

    assert_eq!(
        FacetFinishRefusal::FacetGone.to_string(),
        "The facet position no longer identifies a single facet."
    );
    assert_eq!(
        FacetFinishRefusal::FacetGone.to_string(),
        FACET_POSITION_GONE
    );
    assert_eq!(
        FacetFinishRefusal::NotAFinish.to_string(),
        "Choose a finish from the facet's finish list."
    );
}
