//! A Retarget on the phone carries the material looks in its one undo step, through the job,
//! its run and Apply.

use std::sync::Arc;

use pleochroma_cut_core::{
    ConstraintTier, Design, MaterialSelection, PreformSpec, ScheduleMeta, StoneRenderEffects,
};
use pleochroma_editor::retarget::CrownShift;

use super::{RetargetControls, RetargetJob, RetargetWorker, apply, fingerprint};
use crate::{
    app_state::AppState, operations::OperationPhase, platform::Platform,
    platform_mock::MockPlatform,
};

/// The label of the phone's Retarget step.
const LABEL: &str = "Retarget material and cutting geometry";

fn look_of(material: &str) -> StoneRenderEffects {
    let plain = StoneRenderEffects::default();
    plain.with_material_look(material).unwrap_or(plain)
}

/// A fresh app on a closed 1.72 brilliant in `material`, with that material's look.
fn state_in(material: &str) -> AppState {
    let platform: Arc<dyn Platform> = Arc::new(MockPlatform::default());
    let mut state = AppState::new(platform);
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = MaterialSelection {
        name: Some(material.to_owned()),
        refractive_index_override: Some(1.72),
        ..MaterialSelection::default()
    };
    design.render_effects = look_of(material);
    design.ensure_tier_ids();
    state.session.design = design;
    state
}

/// Runs a Shift to `name` (a higher index, so it is certified without moving an angle) and
/// applies it.
fn retarget_to(state: &mut AppState, name: &str) {
    let controls = RetargetControls {
        target: MaterialSelection {
            name: Some(name.to_owned()),
            refractive_index_override: Some(1.7681),
            ..MaterialSelection::default()
        },
        crown: CrownShift::default(),
        girdle: None,
        search: None,
    };
    let job = RetargetJob::capture(state, controls.clone()).expect("captures");
    let result = job
        .run(&mut RetargetWorker::default(), &|_, _| {})
        .expect("runs");
    let inputs = fingerprint(state, &controls).expect("encodes");
    // As the app does when the run ends: only a completed operation can be applied.
    let generation = state.session.current_generation();
    for phase in [OperationPhase::Running, OperationPhase::Completed] {
        let published = state
            .operations
            .publish(result.identity, generation, inputs, phase);
        assert!(published, "the result of the unchanged design is current");
    }
    apply(state, &result, 0, inputs).expect("applies");
}

fn label(state: &AppState) -> String {
    state
        .session
        .history_entries()
        .last()
        .expect("one step")
        .label
        .clone()
}

/// The phone's Retarget from Labradorite to Sapphire takes the untouched schiller along
/// and the reverse brings its defaults, in one step. Fails on a plain `SetMaterial`.
#[test]
fn a_phone_retarget_carries_the_material_looks_in_one_step() {
    for (source, target) in [("Labradorite", "Sapphire"), ("Sapphire", "Labradorite")] {
        let mut state = state_in(source);
        let original = state.session.design.clone();
        retarget_to(&mut state, target);
        let design = &state.session.design;
        assert_eq!(design.material.name.as_deref(), Some(target));
        assert_eq!(design.render_effects, look_of(target), "{source}");
        assert_eq!(label(&state), LABEL);
        assert!(state.session.undo().expect("undo replays").is_some());
        assert_eq!(state.session.design, original, "one step");
    }
}

/// A changed setting stays; a Retarget within one material changes no effects.
#[test]
fn a_phone_retarget_keeps_changed_settings() {
    let mut state = state_in("Labradorite");
    let structure = state.session.design.render_effects.structure.as_mut();
    structure.expect("schiller").coverage = 0.5;
    let kept = state.session.design.render_effects.structure;
    retarget_to(&mut state, "Sapphire");
    assert_eq!(state.session.design.render_effects.structure, kept);

    let mut state = state_in("Sapphire");
    state.session.design.render_effects.girdle_frosted = true;
    let effects = state.session.design.render_effects;
    retarget_to(&mut state, "Sapphire");
    assert_eq!(state.session.design.render_effects, effects);
}
