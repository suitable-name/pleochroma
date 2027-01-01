//! The variants' comparisons and the Variants lesson.

use pleochroma_cut_core::native::{DesignExtras, DesignMetadata, design_to_string};
use pleochroma_editor::guide::solving_events::VARIANTS_COMPARED;
use pleochroma_web::{
    CompareModel, GuideModel, InspectorModel, TrialsModel, VariantsModel,
    harness::{Browser, Page, database},
};
use slint::{ComponentHandle, Model};

use crate::designs::{center_points, center_points_design, open, type_pavilion_angle};

/// The Variants lesson's comparing step: one variant at 41 degrees, the open design at 43.
fn comparing_step(page: &Page) {
    page.click("Advanced Interface");
    open(page, &center_points(41.0));
    let inspector = page.ui().global::<InspectorModel>();
    page.show_inspector_tab(4);
    inspector.set_history_view(1);
    page.settle();
    // Entering the lesson passes its first step, which waits for the Variants view and so
    // starts from Steps: the view is opened again below, as a walk through the steps leaves it.
    let model = page.ui().global::<VariantsModel>();
    model.invoke_begin_save(-1);
    page.settle();
    model.invoke_submit_form();
    page.wait_ms(500);
    type_pavilion_angle(page, "43");
    page.workers().finish_solves();
    page.enter_lesson_step("solving-variants", "Compare two designs");
    inspector.set_history_view(1);
    page.wait_ms(300);
    assert!(model.get_choices().row_count() >= 2);
}

fn compared(page: &Page) -> bool {
    page.lesson_events()
        .iter()
        .any(|event| event == VARIANTS_COMPARED)
}

fn advanced_on(page: &Page) -> bool {
    page.ui().global::<GuideModel>().get_step_done()
}

/// Clicks "Compare Text" while the library is held back.
fn ask_for_the_text(page: &Page) {
    page.storage().hold(database::Hold::Everything);
    page.scroll_into_view("Compare Text");
    page.click("Compare Text");
    assert!(page.ui().global::<VariantsModel>().get_diff_open());
}

/// The ways out of a comparison that is still waiting for its answer.
#[derive(Debug, Clone, Copy)]
enum Leave {
    Escape,
    Back,
    OtherDesign,
}

/// A text comparison left before its answer opens nothing, reports no comparison, does
/// not advance the lesson and says nothing. Fails when the event is raised for the dropped
/// answer.
#[test]
fn a_left_text_comparison_does_not_complete_the_step() {
    for leave in [Leave::Escape, Leave::Back, Leave::OtherDesign] {
        Browser::new().page(|page| {
            comparing_step(page);
            ask_for_the_text(page);
            match leave {
                Leave::Escape => page.press("Escape"),
                Leave::Back => page.click("Back to Variants"),
                Leave::OtherDesign => {
                    // The step locks file opening: the guide is put away first.
                    page.ui().global::<GuideModel>().set_open(false);
                    page.settle();
                    page.open_design(&center_points(39.0));
                    page.click("Discard");
                }
            }
            page.wait_ms(300);
            let model = page.ui().global::<VariantsModel>();
            assert!(!model.get_diff_open(), "{leave:?}");
            let said = page.toasts();
            page.storage().release_all();
            page.wait_ms(500);
            page.workers().finish_solves();
            assert!(!model.get_diff_open(), "{leave:?}");
            assert_eq!(model.get_diff_rows().row_count(), 0, "{leave:?}");
            assert!(!compared(page), "{leave:?}");
            assert!(!advanced_on(page), "{leave:?}");
            assert!(
                page.toasts()[said.len()..]
                    .iter()
                    .all(|toast| toast.kind != "error" && !toast.message.contains("compar")),
                "{leave:?}: {:?}",
                page.toasts()
            );
        });
    }
}

/// The control: a current text comparison shows the two angles on their own lines and
/// advances the step.
#[test]
fn a_current_text_comparison_shows_its_rows_once() {
    Browser::new().page(|page| {
        comparing_step(page);
        ask_for_the_text(page);
        assert!(!advanced_on(page));
        page.storage().release_all();
        page.wait_ms(500);
        let model = page.ui().global::<VariantsModel>();
        let changed: Vec<String> = model
            .get_diff_rows()
            .iter()
            .filter(|row| row.old_line.is_empty() != row.new_line.is_empty())
            .map(|row| row.text.to_string())
            .collect();
        // The cutting instructions write a pavilion angle negative, in its shortest form.
        for angle in ["a -41 ", "a -43 "] {
            assert_eq!(
                changed.iter().filter(|text| text.contains(angle)).count(),
                1,
                "{angle}: {changed:?}"
            );
        }
        assert!(compared(page));
        assert!(advanced_on(page));
    });
}

/// A design file's text that carries a design id, so opening it again is the same design.
fn text_with_id() -> String {
    let metadata = DesignMetadata {
        id: "6f1c2b7e-0a1d-4c8e-9b21-3d5e7f9a1c4b".to_owned(),
        ..DesignMetadata::default()
    };
    let extras = DesignExtras {
        metadata: Some(&metadata),
        ..DesignExtras::default()
    };
    design_to_string(&center_points_design(41.0), None, &extras).expect("the design saves")
}

#[test]
fn a_trial_saved_from_the_trials_view_gets_a_free_name() {
    Browser::new().page(|page| {
        let text = text_with_id();
        page.click("Advanced Interface");
        open(page, &text);
        let inspector = page.ui().global::<InspectorModel>();
        page.show_inspector_tab(4);
        inspector.set_history_view(1);
        page.settle();
        let model = page.ui().global::<VariantsModel>();
        model.invoke_begin_save(-1);
        page.settle();
        model.set_form_name("Trial 1".into());
        model.invoke_submit_form();
        page.wait_ms(500);

        // A trial of this design, saved while its list has not been read yet.
        open(page, &center_points(39.0));
        page.storage().hold(database::Hold::Everything);
        open(page, &text);
        inspector.set_history_view(2);
        page.settle();
        let trials = page.ui().global::<TrialsModel>();
        trials.invoke_keep_trial();
        page.wait_ms(300);
        let number = trials.get_rows().row_data(0).expect("a trial").number;
        trials.invoke_select(number);
        page.wait_ms(300);
        trials.invoke_save_as_variant();
        page.storage().release_all();
        page.wait_ms(500);
        assert!(
            page.toasts()
                .iter()
                .any(|toast| toast.message == "Saved \"Variant 2\" as a variant."),
            "{:?}",
            page.toasts()
        );
        inspector.set_history_view(1);
        page.wait_ms(500);
        let trial_ones = model
            .get_rows()
            .iter()
            .filter(|row| row.name == "Trial 1")
            .count();
        assert_eq!(trial_ones, 1);

        // An open form is corrected once the list is read.
        open(page, &center_points(39.0));
        page.storage().hold(database::Hold::Everything);
        open(page, &text);
        model.invoke_begin_save(-1);
        page.settle();
        assert_eq!(model.get_form_name(), "Variant 1");
        page.storage().release_all();
        page.wait_ms(500);
        assert_eq!(model.get_form_name(), "Variant 3");
    });
}

/// A picture comparison still opens and reports.
#[test]
fn a_picture_comparison_still_reports() {
    Browser::new().page(|page| {
        comparing_step(page);
        page.scroll_into_view("Compare Pictures");
        page.click("Compare Pictures");
        page.wait_ms(500);
        page.workers().finish_solves();
        assert!(page.ui().global::<CompareModel>().get_is_open());
        assert!(compared(page));
        assert!(advanced_on(page));
    });
}
