//! The web Shift of a design with nothing pinned: the Worker's check of the plan the page
//! built, not an angle-only proposal.

use super::*;

/// The Standard Round Brilliant template with its optical tiers meeting the stone cut so far:
/// the table, culet and girdle keep their `ScaleReference` masts as the block anchors, and no
/// crown or pavilion tier in the retarget scope is pinned.
fn unpinned_brilliant() -> Design {
    let spec = &TEMPLATES[0];
    let mut design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
    design.material = spec.default_material_selection();
    let (scope, _blocks) = retarget::retarget_scope(&design);
    for &index in &scope {
        design.tiers[index].constraint = MeetConstraint::MeetExisting;
    }
    design
}

#[test]
fn web_retarget_refuses_a_nonfinite_source_schedule_index() {
    let mut design = unpinned_brilliant();
    design.material = MaterialSelection::none();
    let expected = RetargetResultData {
        solve_error: "The refractive index cannot be traced. Enter a finite value that stays \
                      above 1 and within range at tracer precision in the Stone tab."
            .to_string(),
        ..RetargetResultData::default()
    };
    for index in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        design.meta.refractive_index = index;
        for mode in [RetargetModeData::Shift, RetargetModeData::Optimize] {
            let params = RetargetParams {
                mode,
                ..quartz_shift()
            };
            let got = retargeted(no_hooks(|hooks| run_retarget(&design, &params, &[], hooks)));
            assert_eq!(got, expected, "{mode:?}");
        }
    }
}

#[test]
fn the_web_shift_of_an_unpinned_design_is_the_checked_one() {
    // Nothing pinned: the page builds the plan and the Worker runs the desktop's check, as it
    // does for a pinned design.
    let design = unpinned_brilliant();
    let (scope, _blocks) = retarget::retarget_scope(&design);
    assert!(
        retarget::anchored_tiers_in(&design, &scope)
            .expect("the scope matches the design")
            .is_empty(),
        "the premise: no crown or pavilion tier in scope is pinned"
    );
    let params = quartz_shift();
    let got = retargeted(no_hooks(|hooks| run_retarget(&design, &params, &[], hooks)));
    assert_eq!(got.solve_error, "");
    assert_ne!(got.rows, Vec::new(), "the shift must offer rows");
    assert!(
        got.validity_headline.starts_with("Valid"),
        "{}",
        got.validity_headline
    );

    // The check the Worker ran on the same inputs: the answer's rows are the checked plan's.
    let target = named_target(params.target.clone());
    let plan = retarget::build_shift_plan(
        &design,
        &target,
        CrownShift {
            fraction: params.crown_fraction,
            scale_by_ratio: params.scale_crown_by_ratio,
            follow_pavilion: params.crown_follows_pavilion,
        },
        &[],
    )
    .expect("the design's source index is usable");
    let (_, check) = retarget::check::run_check(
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
    assert!(check.allows_apply(), "{}", check.validity.headline());
    let candidate = check
        .candidate
        .as_ref()
        .expect("a valid check has a candidate");
    let checked = plan.with_checked(&design, candidate).proposal();
    let expected_rows: Vec<RetargetRowData> =
        checked.rows.iter().map(RetargetRowData::from).collect();
    assert_eq!(got.rows, expected_rows);
    assert_eq!(got.notes, checked.notes);
    assert_eq!(got.validity_headline, check.validity.headline());
    assert_eq!(got.to_anchors(), check.anchors);
}
