//! Verify that the reported parameters describe the changes to the authored tiers.

use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};

use crate::{
    design::Design,
    explore::{MoveFamily, Path, PathStep},
};

pub(super) fn check(root: &Design, path: &Path, material: &GemMaterial, label: &str) {
    let index = f64::from(material.dispersion.evaluate(589.3));
    let safe_floor = index.recip().asin().to_degrees() + 2.0;
    let mut before = root;
    for step in &path.steps {
        match step.family {
            MoveFamily::Remove => removal(before, step, label),
            MoveFamily::Culet => culet(before, step, safe_floor, label),
            MoveFamily::Pavilion => pavilion(before, step, safe_floor, label),
            other => panic!("{label}: no independently checked move for {other:?}"),
        }
        before = &step.design;
    }
}

fn removal(before: &Design, step: &PathStep, label: &str) {
    let &[at] = step.params.tiers.as_slice() else {
        panic!("{label}: a removal identifies exactly one original tier");
    };
    let tier = &before.tiers[at];
    let id = before.tier_id_at(at).expect("the removed tier has a stable ID");
    assert_eq!(step.design.index_of_tier_id(id), None, "{label}");
    assert_eq!(step.design.tiers.len() + 1, before.tiers.len(), "{label}");
    assert_eq!(step.params.angle_deg.map(f64::to_bits), Some(tier.angle_deg.to_bits()), "{label}");
    let mut indices = tier.indices.clone();
    indices.sort_by(f64::total_cmp);
    assert_eq!(step.params.index_set, indices, "{label}");
    assert_eq!(step.params.count_change, Some(-1), "{label}");
    assert_eq!(step.params.extra.as_slice(), &[("facets", -(indices.len().max(1) as f64))], "{label}");
}

fn culet(before: &Design, step: &PathStep, safe_floor: f64, label: &str) {
    let tier = step.design.tiers.last().expect("the Culet move appends a pavilion tier");
    let id = step.design.tier_id_at(before.tiers.len()).expect("the new tier has a stable ID");
    assert_eq!(step.design.tiers.len(), before.tiers.len() + 1, "{label}");
    assert_eq!(before.index_of_tier_id(id), None, "{label}");
    assert_eq!(step.params.corner_tiers, [0, 1], "{label}");
    let shallower_mate = before.tiers[0].angle_deg.abs().min(before.tiers[1].angle_deg.abs());
    assert_eq!(tier.angle_deg.to_bits(), (2.0 - shallower_mate).to_bits(), "{label}");
    assert!(tier.angle_deg < -safe_floor, "{label}: the appended pavilion is above the margin");
    assert_eq!(step.params.angle_deg, Some(-tier.angle_deg), "{label}");
    assert_eq!(step.params.angle_offset_deg, Some(-2.0), "{label}");
    let mut indices = tier.indices.clone();
    indices.sort_by(f64::total_cmp);
    assert_eq!(step.params.index_set, indices, "{label}");
    assert_eq!(step.params.count_change, Some(i32::try_from(indices.len()).expect("fixture facets")), "{label}");
}

fn pavilion(before: &Design, step: &PathStep, safe_floor: f64, label: &str) {
    assert_eq!(step.params.tiers, [0, 1, 2], "{label}");
    assert_eq!(step.design.tiers.len(), before.tiers.len(), "{label}");
    let centidegree_floor = (100.0 * safe_floor).ceil() / 100.0;
    let mut realized_sum = 0.0;
    let mut adopted = 0;
    for (at, tier) in before.tiers.iter().enumerate() {
        let id = before.tier_id_at(at).expect("a pavilion control preserves tier IDs");
        let target = step.design.index_of_tier_id(id).expect("the original tier survives");
        let turned = &step.design.tiers[target];
        assert_eq!(turned.indices, tier.indices, "{label}: pavilion keeps every index");
        if !step.params.tiers.contains(&at) {
            assert_eq!(turned.angle_deg.to_bits(), tier.angle_deg.to_bits(), "{label}: untouched tier {at}");
            continue;
        }
        let original_slope = tier.angle_deg.abs().to_radians().tan();
        let wanted = (0.94 * original_slope).atan().to_degrees().max(centidegree_floor);
        let expected = -((100.0 * wanted).round() / 100.0);
        assert_eq!(turned.angle_deg.to_bits(), expected.to_bits(), "{label}: signed rotation at tier {at}");
        assert!(turned.angle_deg <= -safe_floor, "{label}: critical margin at tier {at}");
        realized_sum += turned.angle_deg.abs().to_radians().tan() / original_slope;
        adopted += usize::from(
            matches!(tier.constraint, MeetConstraint::ScaleReference(_))
                && !matches!(turned.constraint, MeetConstraint::ScaleReference(_)),
        );
        if at == 0 {
            assert_eq!(step.params.angle_deg, Some(-turned.angle_deg), "{label}");
            assert_eq!(step.params.angle_offset_deg, Some(turned.angle_deg.abs() - tier.angle_deg.abs()), "{label}");
        }
    }
    assert_eq!(step.params.amount.map(f64::to_bits), Some((realized_sum / 3.0).to_bits()), "{label}");
    assert_eq!(step.params.extra.as_slice(), &[("adopted", adopted as f64)], "{label}");
}
