//! The Retarget batch every front end applies (the browser's Apply and Keep After call it with
//! no other step of their own).

use pleochroma_cut_core::{
    ConstraintTier, Design, History, MaterialSelection, PreformSpec, ScheduleMeta,
    StoneRenderEffects,
};

use super::{retarget_edit, take_target_material};
use crate::{
    EditorSession,
    retarget::{
        CrownShift, build_plan,
        check::{CheckInputs, MetricsRequest, check_retarget},
        view::resolved_material_from_selection_for_design,
    },
};

/// A closed 1.72 brilliant in `material`, with that material's look as a pick leaves it.
fn design_in(material: &str) -> Design {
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
    design
}

fn look_of(material: &str) -> StoneRenderEffects {
    let plain = StoneRenderEffects::default();
    plain.with_material_look(material).unwrap_or(plain)
}

fn target(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_owned()),
        refractive_index_override: Some(1.7681),
        ..MaterialSelection::default()
    }
}

/// Applies the checked Shift of `design` to `name` through the shared batch.
fn retargeted(design: Design, name: &str) -> EditorSession {
    let selection = target(name);
    let resolved = resolved_material_from_selection_for_design(&selection, &[], &design)
        .expect("a built-in target");
    let plan = build_plan(&design, &resolved, CrownShift::default(), &[])
        .expect("the design names a typed index");
    let check = check_retarget(&CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    });
    let geometry = check.validated_edit(&design).expect("a certified Shift");
    let edit = retarget_edit(&design, geometry, Some(&selection));
    let mut session = EditorSession::with_history(design, History::new());
    session.apply(edit).expect("the Retarget applies");
    session
}

fn label(session: &EditorSession) -> String {
    session
        .history_entries()
        .last()
        .expect("one step")
        .label
        .clone()
}

/// Leaving Labradorite takes its untouched schiller along, in the one Retarget step. Fails
/// on a batch with a plain `SetMaterial`, which keeps the schiller on the sapphire.
#[test]
fn leaving_a_material_with_a_look_takes_the_look_along() {
    let original = design_in("Labradorite");
    assert!(original.render_effects.structure.is_some(), "schiller on");
    let mut session = retargeted(original.clone(), "Sapphire");
    assert_eq!(session.design.material, target("Sapphire"));
    assert_eq!(session.design.render_effects, StoneRenderEffects::default());
    assert_eq!(label(&session), "Retarget for Sapphire");
    assert!(session.undo().expect("undo replays").is_some());
    assert_eq!(session.design, original, "one step");
}

/// Arriving at Labradorite brings exactly its default look. Fails on a plain
/// `SetMaterial`, which leaves the stone without schiller.
#[test]
fn arriving_at_a_material_with_a_look_brings_its_defaults() {
    let original = design_in("Sapphire");
    let mut session = retargeted(original.clone(), "Labradorite");
    assert_eq!(session.design.render_effects, look_of("Labradorite"));
    assert_eq!(label(&session), "Retarget for Labradorite");
    assert!(session.undo().expect("undo replays").is_some());
    assert_eq!(session.design, original);
}

/// A setting the cutter changed stays, the untouched rest of the look goes. Within one
/// material the effects are untouched (the control).
#[test]
fn changed_settings_stay_and_a_retarget_within_one_material_changes_no_effects() {
    let mut changed = design_in("Labradorite");
    let structure = changed.render_effects.structure.as_mut().expect("schiller");
    structure.coverage = 0.5;
    let kept = changed.render_effects.structure;
    let session = retargeted(changed, "Sapphire");
    assert_eq!(session.design.render_effects.structure, kept);
    assert_eq!(
        session.design.render_effects.inclusion_sigma_s.to_bits(),
        0.0_f64.to_bits()
    );

    let mut same = design_in("Sapphire");
    same.render_effects.girdle_frosted = true;
    let effects = same.render_effects;
    let session = retargeted(same, "Sapphire");
    assert_eq!(session.design.render_effects, effects);
    assert_eq!(label(&session), "Retarget for Sapphire");
}

/// A comparison's preview takes the material with its look, as Apply will.
#[test]
fn a_preview_takes_the_material_with_its_look() {
    let mut preview = design_in("Labradorite");
    take_target_material(&mut preview, &target("Sapphire")).expect("applies");
    assert_eq!(preview.material, target("Sapphire"));
    assert_eq!(preview.render_effects, StoneRenderEffects::default());
}
