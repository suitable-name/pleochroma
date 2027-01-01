//! Immutable verified-solve jobs, governed execution and explicit fresh-result pinning.

use crate::{
    app_state::AppState,
    compute_policy::ComputePolicy,
    design_state::DirtyScope,
    operations::{InputFingerprint, OperationIdentity, OperationToken},
};
use pleochroma::geometry::{
    meet_solver::{
        SolveControl, SolveProgress, SolvedTier, VerifiedSolveReport,
        solve_meet_points_verified_with,
    },
    stone_metrics::ExternalProportions,
};
use pleochroma_cut_core::{
    Design,
    native::{DesignExtras, design_to_string},
};
use std::{sync::Arc, time::Duration};

pub struct DeepSolveJob {
    pub token: OperationToken,
    design: Design,
    targets: ExternalProportions,
    policy: Arc<ComputePolicy>,
}

pub struct DeepSolveResult {
    pub identity: OperationIdentity,
    pub solved: Vec<SolvedTier>,
    pub baseline: Vec<SolvedTier>,
    pub report: VerifiedSolveReport,
}

/// The fingerprint of everything a Deep Solve result depends on.
///
/// The native authoring encoding includes exact constraints, identities, material,
/// rough and printed targets. No measured candidate targets enter the fingerprint.
///
/// # Errors
///
/// The encoder's message when the design cannot be written in the native encoding.
pub fn fingerprint(state: &AppState) -> Result<InputFingerprint, String> {
    let text = design_to_string(
        &state.session.design,
        state.session.printed_proportions().as_ref(),
        &DesignExtras::default(),
    )
    .map_err(|error| error.to_string())?;
    Ok(InputFingerprint::from_parts([
        b"deep-solve-v1".as_slice(),
        text.as_bytes(),
    ]))
}

/// The completed Deep Solve result's token, taken before a finish-only edit.
///
/// Also taken before an undo, redo or History jump over finish-only steps, so
/// [`keep_current`] can carry it over. `None` for no result, a running or stale one, and every other operation (Optimize and
/// Retarget score optics, so a finish edit stales them).
#[must_use]
pub fn hold_result(state: &AppState) -> Option<OperationToken> {
    state.operations.hold_geometry_result()
}

/// Re-stamps the held Deep Solve result to the design as it is now (new generation and
/// fingerprint), so it stays current and can still be pinned. Returns whether it did.
pub fn keep_current(state: &mut AppState, held: Option<&OperationToken>) -> bool {
    // The verdict compares with the printed proportions, so it is not carried over their change.
    if state.session.printed_proportions_just_changed() {
        return false;
    }
    let (Some(held), Ok(inputs)) = (held, fingerprint(state)) else {
        return false;
    };
    let generation = state.session.current_generation();
    state.operations.restamp(held, generation, inputs)
}

impl DeepSolveJob {
    /// Captures an immutable job from the current design and starts its operation.
    ///
    /// # Errors
    ///
    /// The availability hint when Deep Solve cannot run on this design, the fingerprint
    /// error when the design cannot be encoded, or a missing-targets message.
    pub fn capture(state: &mut AppState) -> Result<Self, String> {
        let (available, hint) = pleochroma_editor::deep_solve::availability(
            &state.session.design,
            state.session.printed_proportions().as_ref(),
        );
        if !available {
            return Err(hint);
        }
        let inputs = fingerprint(state)?;
        let token = state
            .operations
            .begin(state.session.current_generation(), inputs);
        // The verified search reads geometry and the printed targets only, so a finish-only
        // edit leaves its result valid (see `keep_current`).
        state.operations.mark_geometry_only();
        Ok(Self {
            token,
            design: state.session.design.clone(),
            targets: state
                .session
                .printed_proportions()
                .ok_or_else(|| "Missing printed targets".to_owned())?,
            policy: state.render.compute_policy(),
        })
    }

    /// Runs the verified search.
    ///
    /// Runs only on a dedicated operation queue. Thermal/background interruption
    /// cancels the search at real solver checkpoints; rerunning is a new search.
    ///
    /// # Errors
    ///
    /// A message when the search is interrupted or cancelled, or when the plain or the
    /// verified solve fails.
    pub fn run(self, progress: &dyn Fn(SolveProgress)) -> Result<DeepSolveResult, String> {
        let _permit = self
            .policy
            .acquire(&|| self.token.is_cancelled())
            .ok_or_else(|| "Deep Solve interrupted.".to_owned())?;
        let stop = || self.token.is_cancelled() || self.policy.paused();
        let control = SolveControl::with_stop(&stop).reporting(progress);
        let baseline = self
            .design
            .solve_with(&control)
            .map_err(|error| error.to_string())?;
        if stop() {
            return Err("Deep Solve interrupted.".into());
        }
        let tiers = self
            .design
            .resolved_meet_tier_inputs_with(&control)
            .map_err(|error| {
                if stop() {
                    "Deep Solve interrupted.".to_owned()
                } else {
                    error.to_string()
                }
            })?;
        if stop() {
            return Err("Deep Solve interrupted.".into());
        }
        let (solved, report) = solve_meet_points_verified_with(
            self.design.meta.gear_teeth_abs(),
            &tiers,
            &self.targets,
            &[],
            &control,
        )
        .map_err(|error| error.to_string())?;
        if stop() {
            return Err("Deep Solve interrupted; run again to start a new search.".into());
        }
        Ok(DeepSolveResult {
            identity: self.token.identity,
            solved,
            baseline,
            report,
        })
    }
}

/// Pin one explicitly chosen verified mast, through the shared edit engine.
///
/// # Errors
///
/// A message when the result is stale or interrupted, the report was not accepted, the
/// tier no longer exists, or the edit is refused.
pub fn pin(
    state: &mut AppState,
    result: &DeepSolveResult,
    tier: usize,
    now: Duration,
) -> Result<bool, String> {
    let inputs = fingerprint(state)?;
    let before = state.session.current_generation();
    let identity = state.operations.current_identity_of(result.identity);
    if !state.operations.can_apply(identity, before, inputs) {
        return Err("Deep Solve is stale or interrupted. Run it again before pinning.".into());
    }
    if !result.report.accepted {
        return Err("Only a verified accepted report can pin a mast.".into());
    }
    let mast = result
        .solved
        .get(tier)
        .ok_or_else(|| "This tier no longer exists.".to_owned())?
        .mast;
    let changed = state
        .session
        .pin_tier_mast(tier, mast, now)
        .map_err(|error| error.to_string())?
        .is_some();
    if changed {
        state
            .solve
            .note_edit(before, state.session.current_generation(), DirtyScope::All);
        state.operations.invalidate();
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{operations::OperationPhase, platform_mock::MockPlatform};
    use pleochroma::{
        geometry::meet_solver::{MeetConstraint, VerificationScore, VerificationScores},
        observation::{Observation, ObservationCoverage, ObservationStatus},
    };
    use pleochroma_cut_core::{design::ConcaveTier, templates::TEMPLATES};
    use pleochroma_editor::EditorSession;

    fn printed() -> ExternalProportions {
        ExternalProportions {
            vol_w3: Some(0.62),
            lw: Some(1.0),
            ..ExternalProportions::default()
        }
    }

    /// A session on the first template with the given printed proportions.
    fn state_with(targets: Option<ExternalProportions>) -> AppState {
        let mut state = AppState::new(Arc::new(MockPlatform::default()));
        let template = &TEMPLATES[0];
        state.session = EditorSession::from_template(
            template.fresh_spec(template.default_material_selection()),
            1,
        );
        state.session.seed_printed_proportions(targets);
        state
    }

    /// [`state_with`] with the first tier following a meet (as after "Adopt") instead of
    /// pinned to a fixed mast, which is what gives Deep Solve something to repair. A freshly
    /// built template pins every tier, and Deep Solve declines that.
    fn adopted_state() -> AppState {
        let mut state = state_with(Some(printed()));
        state.session.design.tiers[0].constraint = MeetConstraint::MeetExisting;
        state
    }

    /// A fully measured score: one proportion sample and one mast, both complete.
    fn measured_score(value: f64) -> VerificationScore {
        let measured = ObservationCoverage::new(ObservationStatus::Measured, 1, 1);
        VerificationScore {
            proportions: Observation::new(Some(value), measured),
            masts: measured,
        }
    }

    /// A completed operation of the current inputs, as the worker's answer would leave it.
    fn completed(state: &mut AppState, accepted: bool) -> DeepSolveResult {
        let inputs = fingerprint(state).expect("the design encodes");
        let generation = state.session.current_generation();
        let token = state.operations.begin(generation, inputs);
        for phase in [OperationPhase::Running, OperationPhase::Completed] {
            assert!(
                state
                    .operations
                    .publish(token.identity, generation, inputs, phase)
            );
        }
        DeepSolveResult {
            identity: token.identity,
            solved: Vec::new(),
            baseline: Vec::new(),
            report: VerifiedSolveReport {
                scores: VerificationScores {
                    initial: measured_score(0.2),
                    calibrated: measured_score(0.1),
                    final_score: measured_score(0.01),
                },
                initial_score: 0.2,
                score_after_calibration: 0.1,
                final_score: 0.01,
                accepted,
                overrides_applied: 0,
                anchor_moves_applied: 0,
                pipeline_runs: 1,
            },
        }
    }

    #[test]
    fn a_design_without_printed_proportions_is_declined_before_any_operation_starts() {
        let mut state = state_with(None);
        let Err(error) = DeepSolveJob::capture(&mut state) else {
            panic!("Deep Solve must decline a design that has no printed proportions");
        };
        assert!(error.contains("printed proportions"), "{error}");
        assert!(state.operations.phase().is_none());
    }

    #[test]
    fn capture_starts_one_operation_on_the_current_generation() {
        let mut state = adopted_state();
        let job = DeepSolveJob::capture(&mut state).expect("the template is available");
        assert_eq!(
            job.token.identity.generation,
            state.session.current_generation()
        );
        assert_eq!(state.operations.phase(), Some(&OperationPhase::Preparing));
    }

    /// [`adopted_state`] on the concave fixture instead of the first template.
    fn concave_adopted_state() -> AppState {
        let mut state = adopted_state();
        state.session.design = Design::concave_fixture();
        state.session.design.tiers[1].constraint = MeetConstraint::MeetExisting;
        state
    }

    #[test]
    fn a_concave_design_captures_a_job_that_verifies_the_flat_stone() {
        let mut state = concave_adopted_state();
        assert_ne!(state.session.design.concave_tiers, [] as [ConcaveTier; 0]);
        let job = DeepSolveJob::capture(&mut state).expect("a concave design is available");
        assert_eq!(
            job.token.identity.generation,
            state.session.current_generation()
        );
        assert_eq!(state.operations.phase(), Some(&OperationPhase::Preparing));
    }

    #[test]
    fn the_fingerprint_follows_the_concave_tiers() {
        let mut state = concave_adopted_state();
        let first = fingerprint(&state).expect("a concave design encodes");
        state.session.design.concave_tiers.pop();
        assert_ne!(first, fingerprint(&state).expect("encodes"));
    }

    #[test]
    fn a_concave_design_with_every_tier_pinned_is_still_declined() {
        let mut state = concave_adopted_state();
        for tier in &mut state.session.design.tiers {
            tier.constraint = MeetConstraint::ScaleReference(0.5);
        }
        let Err(error) = DeepSolveJob::capture(&mut state) else {
            panic!("an all-pinned design has nothing for Deep Solve to repair");
        };
        assert!(error.contains("pinned"), "{error}");
        assert!(state.operations.phase().is_none());
    }

    #[test]
    fn the_fingerprint_follows_the_design_and_the_printed_figures() {
        let mut state = state_with(Some(printed()));
        let first = fingerprint(&state).expect("encodes");
        assert_eq!(first, fingerprint(&state).expect("encodes"));

        state.session.seed_printed_proportions(Some(ExternalProportions {
            vol_w3: Some(0.7),
            ..printed()
        }));
        let other_targets = fingerprint(&state).expect("encodes");
        assert_ne!(first, other_targets);

        state.session.seed_printed_proportions(Some(printed()));
        state.session.design.tiers[0].angle_deg += 1.0;
        assert_ne!(first, fingerprint(&state).expect("encodes"));
    }

    /// The fingerprint is the native encoding of the design, which writes the design's color
    /// variant (`[material.color_variant]`), so a recolored stone is another input: a variant,
    /// and one band amplitude of it, each change the fingerprint, and repeating one does not.
    /// Retarget names the design through the same fingerprint and its target selection by its
    /// `Debug` text (which prints a variant), so it follows the variant too.
    #[test]
    fn the_fingerprints_follow_the_designs_color_variant() {
        use crate::retarget::{self, RetargetControls};
        use pleochroma::optics::{
            absorption::{AbsorptionBand, AbsorptionTensor},
            materials::AbsorptionUnit,
        };
        use pleochroma_cut_core::{MaterialSelection, material::VariantChoice};
        use pleochroma_editor::retarget::CrownShift;

        let choice = |peak: f32| VariantChoice {
            key: "sapphire.test".to_owned(),
            label: "Test Pink".to_owned(),
            absorption: AbsorptionTensor::uniaxial(
                vec![AbsorptionBand::new(550.0, 40.0, peak)],
                vec![AbsorptionBand::new(430.0, 40.0, 0.12)],
            ),
            unit: AbsorptionUnit::PerMm,
            reference_path_mm: 7.0,
        };
        let sapphire = || MaterialSelection {
            name: Some("Sapphire".to_owned()),
            ..MaterialSelection::default()
        };

        let mut state = state_with(Some(printed()));
        state.session.design.material = sapphire();
        let plain = fingerprint(&state).expect("encodes");

        state.session.design.material = sapphire().with_color_variant(Some(choice(0.35)));
        let first = fingerprint(&state).expect("encodes");
        assert_ne!(plain, first, "a variant is another input");

        state.session.design.material = sapphire().with_color_variant(Some(choice(0.36)));
        assert_ne!(
            first,
            fingerprint(&state).expect("encodes"),
            "so is a moved band amplitude of the same variant"
        );

        state.session.design.material = sapphire().with_color_variant(Some(choice(0.35)));
        assert_eq!(first, fingerprint(&state).expect("encodes"));

        let controls = |target: MaterialSelection| RetargetControls {
            target,
            crown: CrownShift::default(),
            girdle: None,
            search: None,
        };
        let plain_target = retarget::fingerprint(&state, &controls(sapphire())).expect("encodes");
        let variant_target = retarget::fingerprint(
            &state,
            &controls(sapphire().with_color_variant(Some(choice(0.35)))),
        )
        .expect("encodes");
        assert_ne!(
            plain_target, variant_target,
            "retargeting to a variant is another operation"
        );
    }

    #[test]
    fn a_job_cancelled_before_it_runs_returns_no_result() {
        let mut state = adopted_state();
        let job = DeepSolveJob::capture(&mut state).expect("the template is available");
        job.token.request_cancel();
        assert!(job.run(&|_| {}).is_err());
    }

    #[test]
    fn only_an_accepted_report_can_pin_a_mast() {
        let mut state = state_with(Some(printed()));
        let result = completed(&mut state, false);
        assert_eq!(
            pin(&mut state, &result, 0, Duration::ZERO),
            Err("Only a verified accepted report can pin a mast.".to_owned())
        );
    }

    #[test]
    fn a_tier_the_result_does_not_hold_cannot_be_pinned() {
        let mut state = state_with(Some(printed()));
        let result = completed(&mut state, true);
        assert_eq!(
            pin(&mut state, &result, 0, Duration::ZERO),
            Err("This tier no longer exists.".to_owned())
        );
    }

    /// Whether `result` could be applied to the design as it is now.
    fn applicable(state: &AppState, result: &DeepSolveResult) -> bool {
        let identity = state.operations.current_identity_of(result.identity);
        state.operations.can_apply(
            identity,
            state.session.current_generation(),
            fingerprint(state).expect("encodes"),
        )
    }

    /// A completed Deep Solve result (geometry-only) of the current design.
    fn deep_result(state: &mut AppState) -> DeepSolveResult {
        let result = completed(state, true);
        state.operations.mark_geometry_only();
        result
    }

    /// A haze edit through the finish-edit path, then the Android refresh after it.
    fn haze_edit(state: &mut AppState, sigma: f64) {
        use crate::design_state::apply_keeping_solve;
        use pleochroma_cut_core::Edit;
        let mut effects = state.session.design.render_effects;
        effects.inclusion_sigma_s = sigma;
        apply_keeping_solve(state, Edit::SetRenderEffects { effects }).expect("applies");
        let generation = state.session.current_generation();
        state.operations.invalidate_after_edit(generation);
    }

    #[test]
    fn a_deep_solve_result_stays_current_after_a_haze_edit_and_can_still_pin() {
        let mut state = state_with(Some(printed()));
        let result = deep_result(&mut state);
        let first = result.identity;
        haze_edit(&mut state, 0.4);
        assert!(applicable(&state, &result));
        let now = state.operations.current_identity_of(first);
        assert_eq!(now.generation, state.session.current_generation());
        assert_ne!(now.inputs, first.inputs);
        // The held identity is a stale copy but still names the run, so pin finds it
        // (the empty result has no tier to pin: reached past the staleness check).
        assert_eq!(
            pin(&mut state, &result, 0, Duration::ZERO),
            Err("This tier no longer exists.".to_owned())
        );
        // Undo and redo of the finish step keep it too.
        assert!(crate::design_state::undo(&mut state).is_ok());
        let generation = state.session.current_generation();
        state.operations.invalidate_after_edit(generation);
        assert!(applicable(&state, &result));
        assert!(crate::design_state::redo(&mut state).is_ok());
        let generation = state.session.current_generation();
        state.operations.invalidate_after_edit(generation);
        assert!(applicable(&state, &result));
    }

    #[test]
    fn a_deep_solve_result_goes_stale_after_a_geometry_edit() {
        let mut state = state_with(Some(printed()));
        let result = deep_result(&mut state);
        haze_edit(&mut state, 0.4);
        let angle = state.session.design.tiers[0].angle_deg.abs() + 1.5;
        let edited = crate::design_state::set_angle_value(&mut state, 0, angle, Duration::ZERO)
            .expect("the angle edit applies");
        assert!(edited.changed);
        let generation = state.session.current_generation();
        state.operations.invalidate_after_edit(generation);
        assert!(!applicable(&state, &result));
        assert!(pin(&mut state, &result, 0, Duration::ZERO).is_err());
    }

    #[test]
    fn an_undo_over_the_figures_does_not_renew_a_verdict_on_the_phone() {
        let mut state = adopted_state();
        deep_result(&mut state);
        let held = hold_result(&state);
        assert!(held.is_some());
        state
            .session
            .set_printed_proportions(Some(ExternalProportions {
                lw: Some(1.2),
                ..printed()
            }))
            .expect("applies")
            .expect("a step");
        assert!(!keep_current(&mut state, held.as_ref()));

        let mut state = adopted_state();
        deep_result(&mut state);
        let held = hold_result(&state);
        let mut effects = state.session.design.render_effects;
        effects.inclusion_sigma_s = 0.4;
        state
            .session
            .apply(pleochroma_cut_core::Edit::SetRenderEffects { effects })
            .expect("applies");
        assert!(keep_current(&mut state, held.as_ref()));
        assert!(!keep_current(&mut state, None));
    }

    #[test]
    fn an_optimize_style_result_goes_stale_after_a_haze_edit() {
        let mut state = state_with(Some(printed()));
        // Not marked geometry-only: what Optimize and Retarget results are.
        let result = completed(&mut state, true);
        assert!(applicable(&state, &result));
        haze_edit(&mut state, 0.4);
        assert!(!applicable(&state, &result));
    }

    #[test]
    fn a_running_deep_solve_is_not_carried_over_a_haze_edit() {
        let mut state = adopted_state();
        let job = DeepSolveJob::capture(&mut state).expect("available");
        haze_edit(&mut state, 0.4);
        assert!(job.token.is_cancelled());
        assert_eq!(state.operations.phase(), Some(&OperationPhase::Stale));
    }

    #[test]
    fn a_result_of_inputs_that_changed_is_stale_and_pins_nothing() {
        let mut state = state_with(Some(printed()));
        let result = completed(&mut state, true);
        // The same generation, other authoring data: the fingerprint, not the generation,
        // is what rejects it.
        state.session.design.tiers[0].angle_deg += 1.0;
        let error = pin(&mut state, &result, 0, Duration::ZERO).expect_err("stale");
        assert!(error.contains("stale"), "{error}");
    }
}
