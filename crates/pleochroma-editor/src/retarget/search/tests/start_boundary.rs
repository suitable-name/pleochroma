//! What the search starts from on the lessons' sapphire moved into quartz, read where the
//! first run takes it, with and without Keep the Design's Look.

use super::*;
use crate::retarget::{
    check::{CheckInputs, MetricsRequest, run_check},
    test_fixtures::selection_named,
    view::resolved_material_from_selection_for_design,
};
use pleochroma_cut_core::templates::TEMPLATES;
use std::cell::Cell;

/// The Rich Teaching Design in sapphire.
fn sapphire() -> Design {
    let spec = &TEMPLATES[4];
    let fresh = spec.fresh_spec(spec.default_material_selection());
    let empty = Design::try_fresh_from_spec(fresh).expect("the template's schedule is valid");
    let mut design = Design::new(empty.preform, empty.meta, spec.tiers());
    design.material = empty.material;
    design.material.name = Some("Sapphire".to_owned());
    design.ensure_tier_ids();
    design
}

/// The first run starts from the checked Shift, which differs from the design and clears
/// quartz's critical angle; both searches evaluate candidates, and the one that keeps the
/// look needs no run without the limit. Fails when the search starts from another stone.
#[test]
fn the_sapphire_to_quartz_search_starts_from_the_checked_shift() {
    let design = sapphire();
    let target =
        resolved_material_from_selection_for_design(&selection_named("Quartz"), &[], &design)
            .expect("quartz resolves");
    let plan = build_shift_plan(&design, &target, CrownShift::default(), &[])
        .expect("the source index is usable");
    let (_, check) = run_check(
        &CheckInputs {
            girdle: None,
            design: &design,
            plan: &plan,
            current_gem: None,
            metrics: MetricsRequest::Skip,
        },
        None,
        &|| false,
    )
    .expect("the check completes");
    let checked = check.candidate.expect("the Shift has a stone");
    let main = tier_named(&design, "Pavilion Main");
    // Worked out apart from the search: quartz (1.544) needs a steeper pavilion than this
    // design has.
    let critical = (1.0_f64 / 1.544).asin().to_degrees();
    assert!(design.tiers[main].angle_deg.abs() < critical);

    for keep_look in [true, false] {
        let settings = SearchSettings {
            evaluations: 12,
            seed: 0,
            keep_look,
            girdle: None,
            ..SearchSettings::default()
        };
        let inputs = inputs(&design, &plan, &settings);
        let original = analyze(&design, true).expect("the design solves and closes");
        let (start, verdict) = choose_start(&inputs, &original, &|| false).expect("not stopped");
        assert!(verdict.allows_apply(), "{}", verdict.headline());
        assert_eq!(start.point, StartPoint::Shift);
        let angle = start.attempt.design.tiers[main].angle_deg.abs();
        assert!(angle > critical, "{angle} against {critical}");
        for (tier, (from, expected)) in start
            .attempt
            .design
            .tiers
            .iter()
            .zip(&checked.tiers)
            .enumerate()
        {
            assert!(
                (from.angle_deg - expected.angle_deg).abs() < 1e-9,
                "tier {tier}: {} against {}",
                from.angle_deg,
                expected.angle_deg
            );
        }

        let steps = Cell::new(0_usize);
        let report = run_search(&inputs, &AtomicBool::new(false), &|count, _| {
            steps.set(count);
        })
        .expect("the search runs");
        assert!(steps.get() > 0 && report.evaluations > 0, "{keep_look}");
        assert!(
            matches!(report.start, StartPoint::Shift | StartPoint::Whole),
            "{:?}",
            report.start
        );
        assert!(!report.look_fallback, "{keep_look}");
        assert_eq!(report.keep_look, keep_look);
        if keep_look {
            let best = report.best().expect("an option");
            assert_eq!(best.validity.keeps_look(), Some(true));
        }
    }
}
