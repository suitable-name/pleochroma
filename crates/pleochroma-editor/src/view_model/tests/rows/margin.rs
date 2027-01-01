//! The displayed critical-angle margin and windowing risk.

use crate::view_model::{row_format::tier_margin_and_risk, rows::tier_items_stale};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint};

#[test]
fn the_margin_is_read_at_the_index_the_design_shows() {
    use pleochroma::optics::materials::GemMaterial;

    let mut design = super::super::one_tier_design(MeetConstraint::ScaleReference(0.65));
    design.material.name = Some("Tourmaline".to_owned());
    design.tiers[0].angle_deg = -40.0;
    let stone = GemMaterial::by_name("Tourmaline").expect("a built-in material");
    let n = f64::from(stone.dispersion.n_d());
    let low = n + f64::from(stone.birefringence_delta);
    let row = &tier_items_stale(&design, design.effective_refractive_index_with(&[]))[0];

    assert_eq!(row.margin_text.as_str(), "+2.4\u{b0}");
    assert_eq!(
        row.margin_text.as_str(),
        tier_margin_and_risk(-40.0, Block::Pavilion, n, None).0
    );
    assert_eq!(
        tier_margin_and_risk(-40.0, Block::Pavilion, low, None).0,
        "+1.8\u{b0}"
    );
}

#[test]
fn tier_margin_and_risk_is_not_applicable_for_a_crown_tier_with_no_partner() {
    // A crown tier with no pavilion partner to estimate against reads
    // "nothing to show".
    assert_eq!(
        tier_margin_and_risk(30.0, Block::Crown, 2.417, None),
        (String::new(), -1)
    );
}

#[test]
fn tier_margin_and_risk_is_not_applicable_for_a_girdle_tier() {
    // A girdle tier is classified by its block (magnitude ~90 degrees), not by the angle's
    // size, so `Block::Girdle` reads "nothing to show" whatever the angle is.
    assert_eq!(
        tier_margin_and_risk(90.0, Block::Girdle, 2.417, None),
        (String::new(), -1)
    );
}

#[test]
fn tier_margin_and_risk_is_not_applicable_for_a_flat_table_or_culet() {
    // A 0-degree culet lets light straight through by design: no red badge.
    assert_eq!(
        tier_margin_and_risk(0.0, Block::Pavilion, 1.77, None),
        (String::new(), -1)
    );
    assert_eq!(
        tier_margin_and_risk(0.0, Block::Crown, 1.77, Some(42.0)),
        (String::new(), -1)
    );
}

#[test]
fn a_facet_at_a_fifth_of_a_degree_shows_its_margin() {
    // A tier a fifth of a degree off the horizontal is a sloping facet, not a table or culet:
    // the tier table shows the same margin and risk the retarget reads for it.
    let (text, risk) = tier_margin_and_risk(-0.2, Block::Pavilion, 1.54, None);
    let (margin, expected_risk, is_estimate) =
        crate::retarget::plan::margin_and_risk(Block::Pavilion, -0.2, 1.54, None)
            .expect("a sloping pavilion tier has a margin");
    assert!(!text.is_empty(), "the margin is shown");
    assert_eq!(text, format!("{margin:+.1}\u{b0}"));
    assert_eq!(risk, 2);
    assert!(!is_estimate);
    assert_eq!(expected_risk, pleochroma_cut_core::Risk::Windows);
}

#[test]
fn tier_margin_and_risk_classifies_a_comfortably_safe_pavilion_tier() {
    // Diamond's critical angle is ~24.4 degrees; -40 sits well past it.
    let (text, risk) = tier_margin_and_risk(-40.0, Block::Pavilion, 2.417, None);
    assert_eq!(risk, 0);
    assert!(text.starts_with('+'), "{text}");
}

#[test]
fn tier_margin_and_risk_classifies_a_windowing_pavilion_tier() {
    // -20 is well below diamond's ~24.4 degree critical angle.
    let (text, risk) = tier_margin_and_risk(-20.0, Block::Pavilion, 2.417, None);
    assert_eq!(risk, 2);
    assert!(text.starts_with('-'), "{text}");
}

#[test]
fn tier_margin_and_risk_classifies_a_marginal_pavilion_tier() {
    // A pavilion angle exactly at the critical angle has zero margin -- Marginal,
    // not Safe or Windows.
    let n_d = 2.417;
    let critical = pleochroma_cut_core::critical_angle_deg(n_d);
    let (_, risk) = tier_margin_and_risk(-critical, Block::Pavilion, n_d, None);
    assert_eq!(risk, 1);
}

#[test]
fn tier_margin_and_risk_classifies_a_crown_tier_as_an_estimate_against_a_pavilion_partner() {
    // Diamond's critical angle is ~24.4 degrees; a 34-degree crown facet
    // against a comfortably-safe 41-degree pavilion partner should itself
    // read Safe, suffixed "(est.)" to mark it as an estimate.
    let (text, risk) = tier_margin_and_risk(34.0, Block::Crown, 2.417, Some(41.0));
    assert_eq!(risk, 0);
    assert!(text.ends_with("(est.)"), "{text}");
}
