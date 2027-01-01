use super::*;

/// Wait until geometry has succeeded, then cancel just before the first
/// column. A callback can inspect the memo without blocking the worker.
pub(super) fn stop_before_columns(inputs: &CheckInputs<'_>) {
    use crate::retarget::{metrics::reference::count_columns, validity::preparations};

    let cache = Arc::new(analyze(inputs.design, true));
    let original = cache.as_ref().as_ref().expect("original closes");
    let memo = original.columns.as_ref().expect("original memo");
    preparations::reset();
    let stop = || {
        assert!(memo.try_lock().is_ok(), "stop called under the memo lock");
        preparations::runs() != 0
    };
    let (result, count) = count_columns(|| run_check(inputs, Some(Arc::clone(&cache)), &stop));
    assert_eq!(preparations::runs(), 1);
    assert!(result.is_none());
    assert_eq!(count, 0);
}

#[test]
fn a_stop_after_preparation_abandons_measurement() {
    let design = brilliant();
    let current = resolved(&design.material);
    let target = resolved(&selection_named("Sapphire"));
    let plan = plan_for(&design, &target, CrownShift::default(), &[]);
    stop_before_columns(&CheckInputs {
        design: &design,
        plan: &plan,
        current_gem: Some(&current),
        girdle: None,
        metrics: MetricsRequest::Measure,
    });
}

/// Compare the planes and sized gems that reached the evaluator with a fresh
/// independent solve for each expected trace. Every fixture here has a Shift.
fn measured(
    design: &Design,
    current: Option<&MaterialSelection>,
    target: &MaterialSelection,
    cache: Option<Arc<AnalysisResult>>,
    original_traces: &[&MaterialSelection],
) -> Arc<AnalysisResult> {
    use crate::retarget::metrics::reference::trace_columns;

    let gem = current.map(resolved);
    let plan = plan_for(design, &resolved(target), CrownShift::default(), &[]);
    let inputs = CheckInputs {
        design,
        plan: &plan,
        current_gem: gem.as_ref(),
        girdle: None,
        metrics: MetricsRequest::Measure,
    };
    let ((next, actual), traces) =
        trace_columns(|| run_check(&inputs, cache, &|| false).expect("completed check"));
    let candidate = actual.candidate.as_ref().expect("shifted brilliant");
    assert_ne!(columns::planes(design), columns::planes(candidate));
    let mut expected = Vec::new();
    for selection in original_traces {
        expected.push((columns::planes(design), columns::sized(design, selection)));
    }
    expected.push((
        columns::planes(candidate),
        columns::sized(candidate, target),
    ));
    assert_eq!(traces, expected);
    assert_eq!(actual.metrics, check_retarget(&inputs).metrics);
    next
}

#[test]
fn the_original_columns_are_measured_once_per_material() {
    use pleochroma_cut_core::{Edit, TierFrosting};

    let design = brilliant();
    let diamond = &design.material;
    let sapphire = selection_named("Sapphire");
    let first = measured(
        &design,
        Some(diamond),
        &sapphire,
        None,
        &[diamond, &sapphire],
    );
    let second = measured(
        &design,
        Some(diamond),
        &sapphire,
        Some(Arc::clone(&first)),
        &[],
    );
    assert!(Arc::ptr_eq(&first, &second));

    // Same host and refractive index. Even if the fast percentages happen
    // to agree, a different absorption spectrum requires a fresh trace.
    let blue =
        sapphire
            .clone()
            .with_body_color_bands(None, Some(vec![[550.0, 100.0, 0.12]]), Some(24.5));
    assert_eq!(
        resolved(&blue).n_d().to_bits(),
        resolved(&sapphire).n_d().to_bits()
    );
    assert_ne!(
        columns::sized(&design, &blue),
        columns::sized(&design, &sapphire)
    );
    let changed = measured(&design, Some(diamond), &blue, Some(second), &[&blue]);
    assert!(Arc::ptr_eq(&first, &changed));

    let mut frosted = design.clone();
    frosted
        .apply_edit(Edit::SetTierFrosting {
            index: tier_named(&design, "Pavilion Main"),
            frosting: Some(TierFrosting::Tier),
        })
        .expect("pavilion main exists");
    let rebuilt = measured(
        &frosted,
        Some(diamond),
        &blue,
        Some(changed),
        &[diamond, &blue],
    );
    assert!(!Arc::ptr_eq(&first, &rebuilt));
}

#[test]
fn changing_the_current_material_keeps_the_target_column() {
    let design = brilliant();
    let diamond = &design.material;
    let sapphire = selection_named("Sapphire");
    let first = measured(
        &design,
        Some(diamond),
        &sapphire,
        None,
        &[diamond, &sapphire],
    );
    // A handover can clone the analysis, independently of its outer Arc.
    let cloned = Arc::new(first.as_ref().clone());
    let only_target = measured(&design, None, &sapphire, Some(cloned), &[]);
    let other =
        diamond
            .clone()
            .with_body_color_bands(None, Some(vec![[460.0, 80.0, 0.06]]), Some(17.5));
    let both = measured(
        &design,
        Some(&other),
        &sapphire,
        Some(only_target),
        &[&other],
    );
    let same = measured(&design, Some(&sapphire), &sapphire, Some(both), &[]);
    measured(&design, Some(diamond), &sapphire, Some(same), &[diamond]);
}

#[test]
fn width_and_orientation_each_invalidate_both_original_columns() {
    let mut design = brilliant();
    let diamond = design.material.clone();
    let sapphire = selection_named("Sapphire");
    let run = |stone: &Design, cache| {
        measured(
            stone,
            Some(&diamond),
            &sapphire,
            cache,
            &[&diamond, &sapphire],
        )
    };
    let first = run(&design, None);
    design.girdle_diameter_mm = Some(11.0);
    let resized = run(&design, Some(first));
    design.render_effects.c_axis_override_enabled = true;
    design.render_effects.c_axis_tilt_deg = 90.0;
    design.render_effects.c_axis_azimuth_deg = 0.0;
    run(&design, Some(resized));
}

#[test]
fn a_check_that_skips_the_metrics_traces_nothing() {
    use crate::retarget::metrics::reference::count_columns;

    let design = brilliant();
    let current = resolved(&design.material);
    let plan = plan_for(&design, &target_at(1.7681), CrownShift::default(), &[]);
    let inputs = CheckInputs {
        design: &design,
        plan: &plan,
        current_gem: Some(&current),
        girdle: None,
        metrics: MetricsRequest::Skip,
    };
    let ((cache, skipped), count) =
        count_columns(|| run_check(&inputs, None, &|| false).expect("geometry check"));
    assert_eq!(count, 0);
    assert_eq!(skipped.metrics, RetargetMetrics::default());
    let requested = CheckInputs {
        metrics: MetricsRequest::Measure,
        ..inputs
    };
    let ((_, checked), count) =
        count_columns(|| run_check(&requested, Some(cache), &|| false).expect("measured check"));
    assert_eq!(count, 3);
    assert_eq!(skipped.validity, checked.validity);
    assert_eq!(skipped.candidate, checked.candidate);
}

#[test]
fn a_cached_analysis_is_reused_and_returned() {
    let design = brilliant();
    let target = resolved(&selection_named("Sapphire"));
    let plan = plan_for(&design, &target, CrownShift::default(), &[]);
    let inputs = CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Measure,
    };
    let (first, measured) = run_check(&inputs, None, &|| false).expect("a completed check");
    assert!(measured.metrics.any());
    let ((second, skipped), count) = crate::retarget::metrics::reference::count_columns(|| {
        let geometry = CheckInputs {
            metrics: MetricsRequest::Skip,
            ..inputs
        };
        run_check(&geometry, Some(Arc::clone(&first)), &|| false).expect("a cached check")
    });
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(count, 0);
    assert_eq!(skipped.metrics, RetargetMetrics::default());
    assert_eq!(skipped.candidate, measured.candidate);
    assert_eq!(skipped.validity, measured.validity);
    assert!(Arc::ptr_eq(
        skipped.baseline.as_ref().expect("the original baseline"),
        measured.baseline.as_ref().expect("the same baseline"),
    ));
    let (third, again) = run_check(&inputs, Some(second), &|| false).expect("a measured check");
    assert!(Arc::ptr_eq(&first, &third));
    assert_eq!(again.metrics, measured.metrics);
}

#[test]
fn stale_and_failed_caches_are_rebuilt_before_checking_or_measuring() {
    use crate::retarget::metrics::reference::canonical_column;
    use pleochroma_cut_core::{Edit, TierFrosting};

    let mut polished = brilliant();
    polished.ensure_tier_ids();
    let mut design = polished.clone();
    design
        .apply_edit(Edit::SetTierFrosting {
            index: tier_named(&polished, "Pavilion Main"),
            frosting: Some(TierFrosting::Tier),
        })
        .expect("the pavilion main exists");
    let current = resolved(&design.material);
    let target = resolved(&selection_named("Sapphire"));
    let plan = plan_for(&design, &target, CrownShift::default(), &[]);
    let inputs = CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: Some(&current),
        metrics: MetricsRequest::Measure,
    };
    let gem = columns::sized(&design, &design.material);
    let expected = canonical_column(&design, &gem);
    let unfrosted = columns::sized(&polished, &polished.material);
    assert_ne!(expected, canonical_column(&polished, &unfrosted));
    let wrong_finish = analyze(&polished, true).expect("the polished stone closes");
    let mut wrong_ids = design.clone();
    wrong_ids.tier_ids.swap(0, 1);
    assert!(!wrong_ids.tier_ids_eq(&design));
    let changed_ids = analyze(&wrong_ids, true).expect("the same geometry closes");
    let mut broken = polished;
    for tier in &mut broken.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    let failure = analyze(&broken, true);
    assert!(failure.is_err());
    let fresh = check_retarget(&inputs);
    assert_eq!(fresh.metrics.current_in_current, Some(expected));
    for stale in [Ok(wrong_finish), Ok(changed_ids), failure] {
        let cache = Arc::new(stale);
        let (rebuilt, actual) = run_check(&inputs, Some(Arc::clone(&cache)), &|| false)
            .expect("the current design is checked");
        assert!(!Arc::ptr_eq(&cache, &rebuilt));
        let analysis = rebuilt.as_ref().as_ref().expect("the current stone solves");
        assert!(analysis.reusable_for(&design));
        assert_eq!(actual.metrics, fresh.metrics);
        assert_eq!(actual.validity, fresh.validity);
        assert_eq!(actual.candidate, fresh.candidate);
    }
}

#[test]
fn a_cached_analysis_of_another_design_is_not_reused() {
    let cached_design = brilliant();
    let cache: Arc<AnalysisResult> = Arc::new(analyze(&cached_design, true));
    let design = brilliant_at(1.72);
    let target = resolved(&selection_named("Sapphire"));
    let plan = plan_for(&design, &target, CrownShift::default(), &[]);
    let inputs = CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    };
    let (analysis, actual) =
        run_check(&inputs, Some(Arc::clone(&cache)), &|| false).expect("the check completes");
    assert!(!Arc::ptr_eq(&cache, &analysis));
    let analysis = analysis.as_ref().as_ref().expect("the design solves");
    assert!(analysis.reusable_for(&design));
    assert_eq!(actual, check_retarget(&inputs));
}

/// The original stone is prepared once and measured in both of its gems; the candidate is
/// prepared once for its own column.
#[test]
fn the_original_is_prepared_once_for_both_columns() {
    use crate::retarget::validity::preparations;

    let design = brilliant();
    let current = resolved(&design.material);
    let target = resolved(&selection_named("Sapphire"));
    let plan = plan_for(&design, &target, CrownShift::default(), &[]);
    let inputs = CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: Some(&current),
        metrics: MetricsRequest::Measure,
    };
    preparations::reset();
    let (_, checked) = run_check(&inputs, None, &|| false).expect("a completed check");
    assert!(checked.metrics.current_in_current.is_some());
    assert!(checked.metrics.current_in_target.is_some());
    assert!(checked.metrics.retargeted_in_target.is_some());
    assert_eq!(
        preparations::runs(),
        2,
        "one preparation of the original serves both of its columns, and the candidate is prepared once"
    );
}
