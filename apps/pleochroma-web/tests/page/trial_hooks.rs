//! The trials the apply handlers keep, and the key every trial is filed under.

use pleochroma_editor::trials::TrialOrigin;
use pleochroma_web::{
    BaselineModel, MaterialEditorModel, OptimizeModel, PathsModel, RetargetModel, TierTableModel,
    TrialsModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::solve::SolveRequest;
use slint::ComponentHandle;

use crate::{
    designs::{center_points, design_text, file_text, open, type_pavilion_angle},
    material_editor::{open_editor, open_stage, press_button, rename, stored},
    paths::{go_to_paths, press_button as press_paths_button, rich_text},
    stones::{custom_stone, propose_quartz, sapphire_stone},
    trials::{open_trials, run_optimize, show_trials, waiting_jobs},
};

/// Where each kept trial came from, oldest first.
fn origins(page: &Page) -> Vec<TrialOrigin> {
    page.kept_trials()
        .iter()
        .map(|trial| trial.origin)
        .collect()
}

fn record_every_change(page: &Page) {
    let model = page.ui().global::<TrialsModel>();
    model.set_record_every_change(true);
    model.invoke_record_every_change_toggled(true);
    page.wait_ms(1500);
}

/// An Optimize apply keeps the design before it and then the candidate applied, once
/// each, also with "Record Every Change" on; a later edit adds one more, so the setting is on.
#[test]
fn an_optimize_apply_keeps_the_original_and_the_candidate() {
    Browser::new().page(|page| {
        open_trials(page, &center_points(36.0));
        record_every_change(page);
        let before = design_text(page);
        run_optimize(page);
        page.ui().global::<OptimizeModel>().invoke_apply();
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(3000);
        let applied = design_text(page);
        assert_ne!(applied, before);

        assert_eq!(
            origins(page),
            [TrialOrigin::BeforeOptimize, TrialOrigin::OptimizeCandidate]
        );
        let kept = page.kept_trials();
        assert_eq!(file_text(&kept[0].design), before);
        assert_eq!(file_text(&kept[1].design), applied);

        type_pavilion_angle(page, "44");
        page.workers().finish_solves();
        page.wait_ms(1500);
        assert_eq!(page.kept_trials().len(), 3);
    });
}

/// "Keep as Trial" on a path card makes no edit, so the cutter's next edit is recorded.
#[test]
fn a_path_kept_as_a_trial_does_not_hide_the_next_edit() {
    Browser::new().page(|page| {
        open_trials(page, &rich_text());
        record_every_change(page);
        go_to_paths(page);
        page.workers().finish_solves();
        press_paths_button(page, "Explore Paths");
        page.workers().finish_solves();
        page.ui().global::<PathsModel>().invoke_keep_as_trial(0);
        page.settle();
        assert_eq!(origins(page), [TrialOrigin::PathCandidate]);

        type_pavilion_angle(page, "44");
        page.workers().finish_solves();
        page.wait_ms(1100);
        assert_eq!(
            origins(page),
            [TrialOrigin::PathCandidate, TrialOrigin::Manual]
        );
    });
}

/// A Retarget apply keeps the design before it with the masts it had, once.
#[test]
fn a_retarget_apply_keeps_the_design_before_with_its_masts() {
    Browser::new().page(|page| {
        open_trials(page, &sapphire_stone());
        record_every_change(page);
        let before = design_text(page);
        let masts = page.app().current_solved().map(<[_]>::to_vec);
        assert!(masts.is_some());
        propose_quartz(page);
        page.ui().global::<RetargetModel>().invoke_apply();
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(3000);
        assert_ne!(design_text(page), before);

        assert_eq!(origins(page), [TrialOrigin::BeforeRetarget]);
        let kept = page.kept_trials();
        assert_eq!(file_text(&kept[0].design), before);
        assert_eq!(kept[0].solved, masts);
    });
}

/// A result the design has moved past is refused and keeps nothing, for both features.
#[test]
fn a_stale_apply_keeps_no_trial() {
    Browser::new().page(|page| {
        open_trials(page, &center_points(36.0));
        run_optimize(page);
        type_pavilion_angle(page, "43");
        page.workers().finish_solves();
        let before = design_text(page);
        page.ui().global::<OptimizeModel>().invoke_apply();
        page.wait_ms(300);
        assert_eq!(design_text(page), before);
        assert!(page.kept_trials().is_empty());
    });
    Browser::new().page(|page| {
        open_trials(page, &sapphire_stone());
        propose_quartz(page);
        page.ui().global::<TierTableModel>().invoke_move_tier(0, 1);
        page.wait_ms(300);
        page.workers().finish_solves();
        let before = design_text(page);
        page.ui().global::<RetargetModel>().invoke_apply();
        page.wait_ms(300);
        assert_eq!(design_text(page), before);
        assert!(page.kept_trials().is_empty());
    });
}

/// Figures that arrive for a design that is gone fill nothing, and a trial kept on the
/// new design works.
#[test]
fn late_figures_of_a_replaced_design_fill_nothing() {
    Browser::new().page(|page| {
        open_trials(page, &center_points(41.0));
        // Kept while unsolved and edited again at once: nothing scores it by itself.
        type_pavilion_angle(page, "43");
        page.press("Ctrl+Shift+K");
        type_pavilion_angle(page, "44");
        page.workers().finish_solves();
        page.wait_ms(1500);
        let model = page.ui().global::<TrialsModel>();
        assert!(model.get_rescore_needed());
        model.invoke_rescore();
        page.settle();
        let (worker, _) = waiting_jobs(page, |request| {
            matches!(request, SolveRequest::ScoreDesign { .. })
        })
        .pop()
        .expect("the re-score waits");
        let held = page
            .workers()
            .compute_next(worker)
            .expect("the figures Worker scores the old trial");

        page.open_design(&center_points(39.0));
        page.click("Discard");
        page.wait_ms(300);
        page.workers().deliver(held);
        page.workers().finish_solves();
        page.wait_ms(1500);
        assert!(page.kept_trials().is_empty());

        page.press("Ctrl+Shift+K");
        page.wait_ms(300);
        let kept = page.kept_trials();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].number, 1);
        assert_eq!(file_text(&kept[0].design), design_text(page));
    });
}

/// The key the Baseline strip files the open custom stone's figures under.
#[track_caller]
fn strip_key(page: &Page) -> String {
    let Some((key, _)) = page.baseline_figures() else {
        let strip = page.ui().global::<BaselineModel>();
        panic!(
            "the Baseline is scored: note {:?}, has one {}, busy {}, Workers {:?}",
            strip.get_note(),
            strip.get_has_baseline(),
            strip.get_busy(),
            page.workers().alive()
        );
    };
    key
}

/// Lets the solve and both sides' scoring jobs run, one after another.
fn score(page: &Page) {
    for _ in 0..4 {
        page.wait_ms(1500);
        page.workers().finish_solves();
    }
    page.wait_ms(300);
}

/// A custom material edited in place keeps its name and is other optics: the Baseline's
/// figures are scored again under the new stamp, and the kept trial is offered a re-score,
/// which files it under that stamp. Fails when both are keyed without an optics stamp, so the
/// figures of before still count as current. The control is the same trial before the edit.
#[test]
fn a_material_edited_in_place_offers_a_re_score() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open_stage(page, &center_points(41.0));
        open_editor(page);
        rename(page, "My Garnet");
        press_button(page, "apply-button");
        score(page);
        show_trials(page);
        page.press("Ctrl+Shift+K");
        score(page);
        let model = page.ui().global::<TrialsModel>();
        assert!(!model.get_rescore_needed());
        let kept = page.kept_trials()[0].material_key.clone();
        let strip = strip_key(page);
        assert_eq!(kept, strip);

        open_editor(page);
        rename(page, "My Garnet");
        page.ui()
            .global::<MaterialEditorModel>()
            .set_refractive_index(1.6);
        press_button(page, "save-button");
        page.press("Return");
        score(page);
        let saved = stored(page, "My Garnet").expect("saved");
        assert_eq!(saved.record.refractive_index.to_bits(), 1.6_f32.to_bits());
        // No edit of the design: the Baseline is scored again by the material alone.
        let rescored = strip_key(page);
        assert_ne!(rescored, strip);
        show_trials(page);
        page.wait_ms(500);
        assert!(
            model.get_rescore_needed(),
            "the figures are of the old optics"
        );

        page.click_control("Re-score Trials");
        score(page);
        assert!(!model.get_rescore_needed());
        assert_eq!(page.kept_trials()[0].material_key, rescored);
    });
}

/// A custom material's default Crystal Axis is part of the key of a kept trial, of the design
/// kept before a Retarget and of the Baseline strip, so a trial is not offered a re-score.
#[test]
fn every_trial_key_resolves_the_stored_default_axis() {
    let without = Browser::new().page(|page| {
        open(page, &custom_stone(false));
        page.wait_ms(1500);
        page.workers().finish_solves();
        strip_key(page)
    });
    Browser::new().page(|page| {
        open_trials(page, &custom_stone(true));
        page.wait_ms(1500);
        page.workers().finish_solves();
        let strip = strip_key(page);
        assert_ne!(strip, without, "the axis is part of the key");
        assert!(
            strip.contains(";optics="),
            "the file's material is stamped: {strip}"
        );
        page.press("Ctrl+Shift+K");
        page.wait_ms(1500);
        assert!(!page.ui().global::<TrialsModel>().get_rescore_needed());

        propose_quartz(page);
        page.ui().global::<RetargetModel>().invoke_apply();
        page.wait_ms(300);
        page.workers().finish_solves();
        let kept = page.kept_trials();
        assert_eq!(
            origins(page),
            [TrialOrigin::Manual, TrialOrigin::BeforeRetarget]
        );
        assert_eq!(kept[0].material_key, strip);
        assert_eq!(kept[1].material_key, strip);
    });
}
