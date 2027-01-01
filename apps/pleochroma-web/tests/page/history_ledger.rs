//! The History tools and the relation recipes through their real controls, for the browser
//! evidence ledger: trials, the figures jobs, the Baseline, the figures card, the History
//! views, variants, the compare entry points, Edit as Text and "Do It For Me" on relations.

use pleochroma_editor::{snapshot::SnapshotOrigin, trials::TrialOrigin};
use pleochroma_web::{
    AppModel, BaselineCompareModel, BaselineModel, CompareModel, GuideModel, InspectorModel,
    OptimizeModel, RawTextModel, RetargetModel, TrialsModel, VariantsModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    jobs::{JobKey, Lane},
    solve::SolveRequest,
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, design_text, file_text, open, type_pavilion_angle},
    drags::solid_tab,
    raw_text::{compare_with, draft, open_text},
    relations::relation_of,
    stones::{propose_quartz, sapphire_stone},
    trials::{
        click_row, open_trials, run_optimize, show_trials, trial_numbers, waiting_jobs,
        waiting_solve,
    },
};

/// Lets every job run and the page's timers pass.
fn finish(page: &Page) {
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(1500);
}

/// The first pavilion angle of the design the stone previews.
fn previewed(page: &Page) -> Option<f64> {
    page.previewed()
        .map(|(design, _)| design.tiers[1].angle_deg)
}

/// Fails when the view's Keep as Trial button or the flag on the current Steps row
/// keeps nothing, when a picked row does not show its trial on the stone, or when Delete
/// removes another trial, edits the design or leaves the deleted stone on screen.
#[test]
fn trials_are_kept_by_button_and_row_flag_then_opened_and_deleted() {
    Browser::new().page(|page| {
        open_trials(page, &center_points(41.0));
        page.click_control("Keep as Trial");
        assert_eq!(trial_numbers(page), [1]);

        type_pavilion_angle(page, "43");
        finish(page);
        page.ui().global::<InspectorModel>().set_history_view(0);
        page.settle();
        page.click_control("Keep as Trial");
        assert_eq!(page.kept_trials().len(), 2);
        assert_eq!(page.kept_trials()[1].origin, TrialOrigin::Manual);
        show_trials(page);
        assert_eq!(trial_numbers(page), [1, 2]);

        let open_design = design_text(page);
        click_row(page, 1);
        finish(page);
        assert_eq!(previewed(page), Some(-41.0));
        // The tier table has a Delete button of its own, drawn before the Trials view's.
        page.click_nth_control("Delete", 1);
        finish(page);
        assert_eq!(trial_numbers(page), [2]);
        assert_eq!(previewed(page), None);
        assert_eq!(design_text(page), open_design);
    });
}

/// The control. Fails when Simple offers Keep as Trial or its shortcut keeps one.
#[test]
fn simple_offers_no_way_to_keep_a_trial() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.show_inspector_tab(4);
        assert_eq!(page.control_enabled("Keep as Trial"), None);
        page.press("Ctrl+Shift+K");
        page.wait_ms(300);
        assert!(page.kept_trials().is_empty());
    });
}

/// Fails when Restore is not the picked trial's design or not one undo step, when
/// Compare to Current opens nothing, when Save as Variant... saves the open design instead of
/// the trial's, or when Set as Baseline holds another design.
#[test]
fn the_picked_trials_buttons_act_on_that_trial() {
    Browser::new().page(|page| {
        open_trials(page, &center_points(41.0));
        finish(page);
        let first = design_text(page);
        page.press("Ctrl+Shift+K");
        type_pavilion_angle(page, "43");
        finish(page);
        let second = design_text(page);

        click_row(page, 1);
        page.scroll_into_view("Restore");
        page.click_control("Restore");
        finish(page);
        assert_eq!(design_text(page), first);
        assert_eq!(
            page.toasts().pop().map(|toast| toast.message),
            Some("Restored Trial 1. Undo takes it back in one step.".to_owned())
        );
        page.ui().global::<AppModel>().invoke_undo();
        finish(page);
        assert_eq!(design_text(page), second, "one undo step");

        click_row(page, 1);
        page.scroll_into_view("Set as Baseline");
        page.click_control("Set as Baseline");
        finish(page);
        let (_, baseline) = page.baseline().expect("a Baseline is held");
        assert_eq!(baseline.label, "Trial 1");
        assert_eq!(file_text(&baseline.design), first);

        page.scroll_into_view("Save as Variant...");
        page.click_control("Save as Variant...");
        finish(page);
        page.ui().global::<InspectorModel>().set_history_view(1);
        finish(page);
        let variants = page.ui().global::<VariantsModel>();
        assert_eq!(variants.get_rows().row_count(), 1);
        let row = variants.get_rows().row_data(0).expect("the variant");
        assert_eq!(row.name.as_str(), "Trial 1");
        page.click_control("Open Trial 1");
        finish(page);
        assert_eq!(design_text(page), first, "the trial's design was saved");

        show_trials(page);
        click_row(page, 1);
        page.scroll_into_view("Compare to Current");
        page.click_control("Compare to Current");
        finish(page);
        assert!(page.ui().global::<CompareModel>().get_is_open());
    });
}

/// Fails when the note typed for the picked trial is not stored on it, or when its
/// star does not stick.
#[test]
fn a_trial_keeps_its_note_and_its_star() {
    Browser::new().page(|page| {
        open_trials(page, &center_points(41.0));
        page.press("Ctrl+Shift+K");
        finish(page);
        click_row(page, 1);
        let shown = page.ui().global::<TrialsModel>();
        assert_eq!(
            shown.get_legend_text().as_str(),
            pleochroma_editor::trials::LEGEND_TEXT
        );
        assert_eq!(shown.get_figures_against().as_str(), "VS BASELINE");
        page.scroll_into_view("Trial Note");
        page.click_control("Trial Note");
        page.type_text("steeper");
        page.press("Return");
        page.wait_ms(300);
        assert_eq!(page.kept_trials()[0].note, "steeper");
        assert!(!page.kept_trials()[0].starred);
        page.scroll_into_view("Star");
        page.click_control("Star");
        page.wait_ms(300);
        assert!(page.kept_trials()[0].starred);
    });
}

/// Fails when the page does not submit a design's score under a card key, or the
/// pattern under its own key, on the figures lane: on the analysis lane either would cancel
/// or wait for the HUD, the tilt sweep and the Angle Sweep.
#[test]
fn the_card_score_and_the_pattern_run_on_the_figures_lane() {
    Browser::new().page(|page| {
        open_trials(page, &center_points(41.0));
        finish(page);
        type_pavilion_angle(page, "43");
        let _ = page.workers().boot();
        while !waiting_jobs(page, |request| matches!(request, SolveRequest::Solve)).is_empty() {
            let (worker, _) = waiting_solve(page);
            assert!(page.workers().run_next(worker));
        }
        page.wait_ms(600);
        let figures = page.running_job(Lane::Figures);
        assert!(matches!(figures, Some(JobKey::Card(_))), "{figures:?}");
        assert!(!matches!(
            page.running_job(Lane::Analysis),
            Some(JobKey::Card(_))
        ));

        finish(page);
        page.press("Ctrl+Shift+K");
        finish(page);
        click_row(page, 1);
        page.ui().global::<TrialsModel>().invoke_measure_pattern();
        page.settle();
        assert_eq!(page.running_job(Lane::Figures), Some(JobKey::Pattern));
    });
}

/// The words the Baseline is labelled with.
fn baseline_words(page: &Page) -> String {
    page.ui().global::<BaselineModel>().get_label().to_string()
}

/// Fails when an opened design, an Optimize apply or Set as Baseline installs no
/// Baseline, one of another design, or one worded as another origin.
#[test]
fn opening_optimizing_and_setting_each_install_their_baseline() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(36.0));
        finish(page);
        let words = baseline_words(page);
        assert!(words.starts_with("Baseline: opened"), "{words}");

        run_optimize(page);
        page.ui().global::<OptimizeModel>().invoke_apply();
        finish(page);
        let words = baseline_words(page);
        assert!(words.starts_with("Baseline: after Optimize"), "{words}");
        let (_, baseline) = page.baseline().expect("a Baseline is held");
        assert_eq!(file_text(&baseline.design), design_text(page));
        assert!(matches!(baseline.origin, SnapshotOrigin::Taken));

        type_pavilion_angle(page, "44");
        finish(page);
        page.ui().global::<BaselineModel>().invoke_set_baseline();
        finish(page);
        let words = baseline_words(page);
        assert!(words.starts_with("Baseline: set"), "{words}");
        let (_, baseline) = page.baseline().expect("a Baseline is held");
        assert_eq!(file_text(&baseline.design), design_text(page));
    });
}

/// Fails when a Retarget apply installs no Baseline or one not marked as its origin,
/// which the Optimize comparison reads as its original.
#[test]
fn a_retarget_apply_installs_its_baseline() {
    Browser::new().page(|page| {
        open(page, &sapphire_stone());
        finish(page);
        propose_quartz(page);
        page.ui().global::<RetargetModel>().invoke_apply();
        finish(page);
        let words = baseline_words(page);
        assert!(words.starts_with("Baseline: after Retarget"), "{words}");
        let (_, baseline) = page.baseline().expect("a Baseline is held");
        assert_eq!(file_text(&baseline.design), design_text(page));
        assert!(matches!(baseline.origin, SnapshotOrigin::RetargetApply));
    });
}

/// Fails when the Baseline menu offers Compare without a Baseline, when its
/// Compare does not open the table, when Compare Visually... opens no compare window, or when
/// either of the two does not complete its lesson step.
#[test]
fn the_baseline_menu_opens_the_table_and_the_table_the_compare_window() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        // Without a design the dock has no command bar, so no Baseline menu at all. An opened
        // design installs its Baseline at once.
        assert_eq!(page.control_enabled("Baseline"), None);
        assert_eq!(page.control_enabled("Compare to Baseline"), None);

        open(page, &center_points(41.0));
        finish(page);
        type_pavilion_angle(page, "43");
        finish(page);
        let guide = page.ui().global::<GuideModel>();
        let panel = page.ui().global::<BaselineCompareModel>();
        page.enter_lesson_step("solving-snapshot-compare", "Compare to the Baseline");
        assert!(!guide.get_step_done());
        page.click_control("Baseline");
        page.click_control("Compare to Baseline");
        page.wait_ms(300);
        page.workers().finish_solves();
        assert!(panel.get_compare_open());
        let first = panel.get_rows().row_data(0).expect("the table has a row");
        assert_eq!(first.place.as_str(), "Tier #1");
        assert!(guide.get_step_done(), "the table is open");

        page.enter_lesson_step("solving-snapshot-compare", "See both stones");
        assert!(!guide.get_step_done());
        page.click_control("Compare Visually...");
        page.wait_ms(300);
        assert!(page.ui().global::<CompareModel>().get_is_open());
        assert!(guide.get_step_done(), "the window is open");
    });
}

/// Fails when the Solid view's card loses Keep as Trial in Advanced, or offers it,
/// or anything but the FACE-UP title, in Simple.
#[test]
fn the_figures_card_keeps_a_trial_in_advanced_only() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        // In a short view the card starts folded, without its button.
        page.resize(1600, 1600);
        open(page, &center_points(41.0));
        solid_tab(page);
        finish(page);
        assert!(!page.has("FACE-UP"));
        page.click_control("Keep as Trial");
        page.wait_ms(300);
        assert_eq!(page.kept_trials().len(), 1);

        page.click("Simple Interface");
        page.wait_ms(300);
        assert!(page.has("FACE-UP"));
        assert_eq!(page.control_enabled("Keep as Trial"), None);
    });
}

/// Fails when a segment shows another view, when the lesson does not hear which view
/// is shown, or when Simple keeps a view other than Steps or a segment bar.
#[test]
fn the_history_segments_pick_the_view_and_the_lesson_hears_it() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        page.show_inspector_tab(4);
        let inspector = page.ui().global::<InspectorModel>();
        let guide = page.ui().global::<GuideModel>();
        page.enter_lesson_step("solving-variants", "Open the Variants view");
        page.wait_ms(300);
        assert!(!guide.get_step_done(), "Steps is shown");
        page.click_control("Variants");
        page.wait_ms(300);
        assert_eq!(inspector.get_history_view(), 1);
        assert!(guide.get_step_done());
    });
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        page.show_inspector_tab(4);
        let inspector = page.ui().global::<InspectorModel>();
        page.click_control("Trials");
        assert_eq!(inspector.get_history_view(), 2);
        assert!(page.has("Record Every Change"));
        page.click_control("Steps");
        assert_eq!(inspector.get_history_view(), 0);
        page.click_control("Trials");
        page.click("Simple Interface");
        page.wait_ms(300);
        assert_eq!(inspector.get_history_view(), 0);
        assert_eq!(page.control_enabled("Trials"), None);
        assert!(!page.has("Record Every Change"));
    });
}

/// Fails when "Do It For Me" on a History view step leaves the view as it was.
#[test]
fn a_lesson_recipe_switches_the_history_view() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        page.show_inspector_tab(4);
        page.enter_lesson_step("solving-variants", "Open the Variants view");
        page.wait_ms(300);
        page.ui().global::<GuideModel>().invoke_go_on();
        page.wait_ms(300);
        assert_eq!(page.ui().global::<InspectorModel>().get_history_view(), 1);
    });
}

/// The name and note of the only variant listed.
fn only_variant(page: &Page) -> (String, String, bool) {
    let rows = page.ui().global::<VariantsModel>().get_rows();
    assert_eq!(rows.row_count(), 1);
    let row = rows.row_data(0).expect("the variant");
    (row.name.to_string(), row.note.to_string(), row.opened_from)
}

/// Replaces the text of the focused form field and presses Return.
fn submit_field(page: &Page, text: &str) {
    page.press("Ctrl+A");
    page.type_text(text);
    page.press("Return");
    finish(page);
}

/// Fails when Save as Variant..., the note, Rename, Open or Delete of the Variants
/// view do not reach the library, when Open is not one undo step back to the saved design, or
/// when Delete leaves the variant listed.
#[test]
fn a_variant_is_saved_noted_renamed_opened_and_deleted() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        finish(page);
        let saved = design_text(page);
        page.show_inspector_tab(4);
        page.click_control("Variants");
        finish(page);
        page.click_control("Save as Variant...");
        submit_field(page, "Steep");
        assert_eq!(
            only_variant(page),
            ("Steep".to_owned(), String::new(), true)
        );

        page.click_control("More for Steep");
        page.click_control("Edit the Note of Steep");
        submit_field(page, "keep this");
        assert_eq!(only_variant(page).1, "keep this");
        page.click_control("More for Steep");
        page.click_control("Rename Steep");
        submit_field(page, "Keeper");
        assert_eq!(only_variant(page).0, "Keeper");
        assert_eq!(only_variant(page).1, "keep this");

        type_pavilion_angle(page, "43");
        finish(page);
        let changed = design_text(page);
        page.click_control("Open Keeper");
        finish(page);
        assert_eq!(design_text(page), saved);
        page.ui().global::<AppModel>().invoke_undo();
        finish(page);
        assert_eq!(design_text(page), changed, "one undo step");

        page.click_control("More for Keeper");
        page.click_control("Delete Keeper");
        let confirm = page.ui().global::<VariantsModel>().get_form_ok();
        // The tier table's Delete button stays behind the dialog, drawn before it.
        page.click_nth_control(&confirm, 1);
        finish(page);
        assert_eq!(
            page.ui().global::<VariantsModel>().get_rows().row_count(),
            0
        );
        assert_eq!(design_text(page), changed);
    });
}

/// Fails when Close drops unapplied edits without asking, when Keep Editing loses
/// them, when Revert does not write the design's text again, or when discarding edits the
/// design.
#[test]
fn closing_and_reverting_ask_before_the_edits_are_lost() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        open_text(page);
        let model = page.ui().global::<RawTextModel>();
        let base = model.get_text().to_string();
        // The .asc writer writes an angle in its shortest form, a pavilion angle negative.
        let edited = base.replace("a -41 ", "a -43 ");
        assert_ne!(edited, base);
        let before = design_text(page);

        draft(page, &edited);
        page.click_control("Close");
        assert!(model.get_is_open() && model.get_confirm_discard());
        page.click_control("Keep Editing");
        assert!(model.get_is_open() && !model.get_confirm_discard());
        assert_eq!(model.get_text().as_str(), edited);

        page.click_control("Revert");
        assert!(model.get_confirm_revert());
        page.click_control("Revert");
        finish(page);
        assert_eq!(model.get_text().as_str(), base);

        draft(page, &edited);
        page.click_control("Close");
        page.click_control("Discard Edits");
        page.wait_ms(300);
        assert!(!model.get_is_open());
        assert_eq!(design_text(page), before);
    });
}

/// The pavilion angles of the lines a comparison with the saved file removes and adds.
fn compared_with_saved(page: &Page) -> (String, String) {
    open_text(page);
    compare_with(page, "Saved File on Disk");
    let rows = page.ui().global::<RawTextModel>().get_diff_rows();
    let of_kind = |kind: i32| {
        rows.iter()
            .filter(|row| row.kind == kind)
            .map(|row| row.text.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let answer = (of_kind(2), of_kind(1));
    page.click_control("Back to the Text");
    page.click_control("Close");
    page.wait_ms(300);
    answer
}

/// Fails when Saved File on Disk is not the file opened, when Save Design does not
/// replace it with the downloaded one, or when Save .asc does.
#[test]
fn the_compared_saved_file_follows_open_and_save_design() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        finish(page);
        type_pavilion_angle(page, "43");
        finish(page);
        let (removed, added) = compared_with_saved(page);
        assert!(removed.contains("a -41 "), "{removed}");
        assert!(added.contains("a -43 "), "{added}");

        page.ui().global::<AppModel>().invoke_save_design();
        finish(page);
        assert_eq!(page.downloads().len(), 1);
        type_pavilion_angle(page, "44");
        finish(page);
        page.ui().global::<AppModel>().invoke_save_asc();
        finish(page);
        assert_eq!(page.downloads().len(), 2);
        let (removed, added) = compared_with_saved(page);
        assert!(removed.contains("a -43 "), "{removed}");
        assert!(!removed.contains("a -41 "), "{removed}");
        assert!(added.contains("a -44 "), "{added}");
    });
}

/// Starts `lesson` and presses the panel's button until the step titled `title` is open.
fn reach(page: &Page, title: &str) {
    let guide = page.ui().global::<GuideModel>();
    for _ in 0..10 {
        if guide.get_current().title == title {
            page.wait_ms(500);
            return;
        }
        guide.invoke_go_on();
        page.wait_ms(3000);
        page.workers().finish_solves();
        page.wait_ms(2000);
    }
    panic!("the lesson never reached {title:?}");
}

fn start_lesson(page: &Page, lesson: &str) {
    page.ui()
        .global::<GuideModel>()
        .invoke_start_guide(lesson.into());
    page.wait_ms(500);
    page.workers().finish_solves();
}

/// "Do It For Me" on the open step, and everything it starts.
fn do_it(page: &Page) {
    page.ui().global::<GuideModel>().invoke_go_on();
    page.wait_ms(1000);
    page.workers().finish_solves();
    page.wait_ms(500);
}

/// Fails when "Do It For Me" generates the Keep Linked lesson's ladder unlinked, or
/// does not free the rung it says it frees.
#[test]
fn do_it_for_me_links_a_ladder_and_frees_a_rung() {
    Browser::new().page(|page| {
        start_lesson(page, "tiers-linked-series");
        reach(page, "Generate a linked ladder");
        do_it(page);
        assert_eq!(relation_of(page, "Step2").as_deref(), Some("Step1 + 4"));
        assert_eq!(relation_of(page, "Step3").as_deref(), Some("Step1 + 8"));
        reach(page, "Free a rung");
        do_it(page);
        assert_eq!(relation_of(page, "Step3"), None);
        assert_eq!(relation_of(page, "Step2").as_deref(), Some("Step1 + 4"));
    });
}

/// Fails when "Do It For Me" does not write the Tier Relations lesson's relation, or
/// does not remove it again.
#[test]
fn do_it_for_me_writes_a_relation_and_removes_it() {
    Browser::new().page(|page| {
        start_lesson(page, "tiers-relations");
        reach(page, "Make Pavilion Main follow Crown Main");
        do_it(page);
        assert_eq!(
            relation_of(page, "Pavilion Main").as_deref(),
            Some("[Crown Main] + 6.5")
        );
        reach(page, "Stop following");
        do_it(page);
        assert_eq!(relation_of(page, "Pavilion Main"), None);
    });
}
