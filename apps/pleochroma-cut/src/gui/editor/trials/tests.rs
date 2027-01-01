//! "Re-score Trials" through the desktop's own job: what it hands the scoring thread and the key
//! it files each figure under. The rules of the list (keys, rows, sorts, the edit watch and the
//! gate) are tested in `pleochroma_editor::trials`.

use super::{
    Hub, TrialOrigin,
    rescore::{self, Job, Outcome},
    test_support::{brilliant, score},
};
use pleochroma_cut_core::{Design, MaterialSelection, StoneRenderEffects};
use pleochroma_editor::{
    material_lookup::{EditorMaterialLookup, resolve_stone_material},
    trials::{Mismatch, TrialDraft, mismatch, trial_key},
};
use std::sync::{Mutex, atomic::AtomicBool};

#[test]
fn a_window_that_comes_back_before_there_is_one_is_taken() {
    super::window_came_back();
    super::window_came_back();
}

/// Two trials of one design that differ only in their Crystal Axis,
/// re-scored while the design itself sits at a third orientation, are scored under the axis of
/// the design now (the lead's decision): both get the figures of a direct evaluation under that
/// axis (they differ from the figures under the trial's own, a strongly birefringent stone),
/// and both are filed under the key that names that axis, so they no longer read as another
/// axis. A trial scored in its own orientation and filed under the design's effects would be
/// wrong.
#[test]
fn rescoring_scores_each_trial_under_the_axis_of_the_design_now_and_files_it_there() {
    let design = brilliant();
    let rutile = MaterialSelection {
        name: Some("Rutile".to_owned()),
        ..MaterialSelection::none()
    };
    let at = |tilt: f64| StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: tilt,
        c_axis_azimuth_deg: 0.0,
        ..StoneRenderEffects::default()
    };
    let (flat, upright, now) = (at(0.0), at(90.0), at(45.0));
    let mut now_design = design_with(&design, &now);
    now_design.material = rutile.clone();
    let current_key = trial_key(&rutile, &now, None);

    let mut hub = Hub::default();
    for effects in [flat, upright] {
        hub.book.list.push(TrialDraft {
            design: design_with(&design, &effects),
            solved: None,
            metrics: None,
            material_key: trial_key(&rutile, &effects, None),
            design_epoch: 1,
            label: String::new(),
            origin: TrialOrigin::Manual,
        });
    }
    let items = hub.rescore_items(&now_design);
    assert_eq!(
        items.len(),
        2,
        "both differ from the design now in their axis"
    );

    let material = resolve_stone_material(
        &rutile,
        now_design.meta.refractive_index,
        &EditorMaterialLookup::new(&[]),
    )
    .expect("Rutile is a built-in material");
    let job = Job {
        items,
        material: material.clone(),
    };
    let results = Mutex::new(Vec::new());
    rescore::run(&job, &AtomicBool::new(false), &results);
    let done = results.into_inner().expect("the lock is not poisoned");
    assert_eq!(done.len(), 2);

    let under_now = score(&design_with(&design, &now), &material);
    assert_eq!(done[0].outcome, Outcome::Figures(Box::new(under_now)));
    assert_eq!(done[1].outcome, Outcome::Figures(Box::new(under_now)));
    let under_flat = score(&design_with(&design, &flat), &material);
    assert_ne!(
        under_flat, under_now,
        "control: the axis changes the figures"
    );
    for filed in done.iter().map(|scored| &scored.filed_under) {
        assert_eq!(
            *filed, current_key,
            "filed under the axis it was scored under"
        );
        assert_eq!(mismatch(filed, &current_key), None);
    }
    assert_eq!(
        mismatch(&trial_key(&rutile, &flat, None), &current_key),
        Some(Mismatch::Axis),
        "before the re-score the trial was another axis"
    );
}

/// `design` with `effects` as its stone effects.
fn design_with(design: &Design, effects: &StoneRenderEffects) -> Design {
    let mut copy = design.clone();
    copy.render_effects = *effects;
    copy
}
