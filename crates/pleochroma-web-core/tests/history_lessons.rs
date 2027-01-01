//! The goals of the History lessons on the web: each step is judged from the design, the
//! events the page reports and the tabs it shows.

use pleochroma_editor::{
    EditorSession,
    guide::{
        GuideCatalog, GuideStep, HistoryView, InspectorTab, StartingState, WebLibrary,
        lesson_start_spec,
        solving_events::{
            COMPARE_OPENED, RAW_TEXT_DIFF_SHOWN, SNAPSHOT_TAKEN, TRIAL_KEPT, TRIAL_RESTORED,
            VARIANT_SAVED, VARIANTS_COMPARED,
        },
        tier_position,
    },
};
use pleochroma_web_core::{
    guide_judge::{UiFacts, goal_is_met},
    guide_perform::{Atom, plan},
};

/// The Edit as Text lesson waits for a Baseline, then for the text compared with it and the
/// crown applied at 36 degrees, and its Undo step holds on the start design again.
#[test]
fn the_edit_as_text_lesson_goals_on_the_web() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("solving-raw-text", WebLibrary::Unavailable)
        .expect("the Edit as Text lesson is offered on the web");
    assert_eq!(guide.steps.len(), 4);
    let facts = UiFacts::default();
    let mut session = EditorSession::from_template(lesson_start_spec(5), 5);

    let baseline = &guide.steps[0];
    assert_eq!(baseline.title, "Set a Baseline");
    assert_eq!(baseline.highlight_target, "snapshot_button");
    assert!(
        !goal_is_met(baseline, Some(&session.design), &facts, &[]),
        "no Baseline has been set yet"
    );
    assert!(
        goal_is_met(
            baseline,
            Some(&session.design),
            &facts,
            &[SNAPSHOT_TAKEN.to_owned()]
        ),
        "a Baseline set completes the first step"
    );

    let edit = &guide.steps[1];
    assert_eq!(edit.title, "Edit the instructions as text");
    assert!(
        goal_is_met(&guide.steps[2], Some(&session.design), &facts, &[]),
        "the Undo step holds on the design the lesson starts from"
    );
    let compared = [RAW_TEXT_DIFF_SHOWN.to_owned()];
    assert!(
        !goal_is_met(edit, Some(&session.design), &facts, &compared),
        "the comparison event alone does not move Crown Main to 36 degrees"
    );
    let crown =
        tier_position(&session.design, "Crown Main").expect("the template has a Crown Main tier");
    session
        .set_tier_angle_from_text(crown, "36")
        .expect("the crown angle reads");
    assert!(
        !goal_is_met(edit, Some(&session.design), &facts, &[]),
        "Crown Main at 36 degrees without the comparison event does not complete the step"
    );
    assert!(
        goal_is_met(edit, Some(&session.design), &facts, &compared),
        "the text compared with the Baseline and applied completes the step"
    );

    let undo = &guide.steps[2];
    assert_eq!(undo.title, "Undo the text edit");
    assert!(
        !goal_is_met(undo, Some(&session.design), &facts, &[]),
        "the crown is still at 36 degrees before the undo"
    );
    session
        .undo()
        .expect("undo works")
        .expect("the angle edit is one undo step");
    assert!(
        goal_is_met(undo, Some(&session.design), &facts, &[]),
        "after Undo the template's own crown and pavilion meet the step"
    );

    let saved = &guide.steps[3];
    assert_eq!(saved.title, "The saved file and what the text leaves out");
    assert!(saved.is_manual(), "the saved-file step is a reading step");
}

/// The Variants lesson waits for the library: its first step is met when the History tab
/// shows the Variants view, saving a variant completes both saving steps, the template's own
/// angles complete the step that goes back to the first variant, and the comparison step
/// waits for its own event and not the compare window's.
#[test]
fn the_variants_lesson_goals_on_the_web() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("solving-variants", WebLibrary::Available)
        .expect("the Variants lesson is offered once the library has opened");
    assert_eq!(guide.steps.len(), 8);
    let StartingState::Template(card) = guide.starting_state else {
        panic!("the Variants lesson starts from a template");
    };
    let template_index = i32::try_from(card).expect("a gallery card index");
    let session =
        EditorSession::try_from_template(lesson_start_spec(template_index), template_index)
            .expect("the lesson's template starts a session");
    let steps_view = UiFacts {
        inspector_tab: InspectorTab::History.index(),
        history_view: Some(HistoryView::Steps),
        ..UiFacts::default()
    };
    let variants_view = UiFacts {
        history_view: Some(HistoryView::Variants),
        ..steps_view.clone()
    };
    let open = &guide.steps[0];
    assert_eq!(open.title, "Open the Variants view");
    assert!(
        !goal_is_met(open, Some(&session.design), &steps_view, &[]),
        "the Steps view leaves the first step unmet"
    );
    assert!(
        goal_is_met(open, Some(&session.design), &variants_view, &[]),
        "the Variants view completes the first step"
    );
    assert_eq!(
        plan(
            open.perform
                .as_ref()
                .expect("the step opening the Variants view has a recipe")
        ),
        Ok(vec![
            Atom::InspectorTab(InspectorTab::History.index()),
            Atom::HistoryView(HistoryView::Variants),
        ]),
        "Do It For Me opens the History tab on the Variants view"
    );
    let no_events: &[String] = &[];
    let saved = [VARIANT_SAVED.to_owned()];
    for at in [1, 3] {
        let step = &guide.steps[at];
        assert!(
            !goal_is_met(step, Some(&session.design), &variants_view, no_events),
            "step {at} waits for a variant saved"
        );
        assert!(
            goal_is_met(step, Some(&session.design), &variants_view, &saved),
            "a variant saved completes step {at}"
        );
    }
    assert!(
        goal_is_met(
            &guide.steps[4],
            Some(&session.design),
            &variants_view,
            no_events
        ),
        "the template starts with its own crown and pavilion"
    );
    let compare = &guide.steps[6];
    assert_eq!(compare.title, "Compare two designs");
    assert!(
        !goal_is_met(
            compare,
            Some(&session.design),
            &variants_view,
            &[COMPARE_OPENED.to_owned()]
        ),
        "opening the compare window does not complete the Variants comparison step"
    );
    assert!(
        goal_is_met(
            compare,
            Some(&session.design),
            &variants_view,
            &[VARIANTS_COMPARED.to_owned()]
        ),
        "comparing two variants completes the step"
    );
}

fn trials_view_facts() -> UiFacts {
    UiFacts {
        inspector_tab: InspectorTab::History.index(),
        history_view: Some(HistoryView::Trials),
        ..UiFacts::default()
    }
}

/// The step that opens the Trials view waits for that view, and its recipe opens it.
fn assert_open_trials_view_step(open: &GuideStep, session: &EditorSession) {
    let steps_view = UiFacts {
        inspector_tab: InspectorTab::History.index(),
        history_view: Some(HistoryView::Steps),
        ..UiFacts::default()
    };
    let trials_view = trials_view_facts();
    assert_eq!(steps_view.inspector_tab, 4);
    assert!(
        !goal_is_met(open, Some(&session.design), &steps_view, &[]),
        "the Steps view leaves the Trials step unmet"
    );
    assert!(
        goal_is_met(open, Some(&session.design), &trials_view, &[]),
        "the Trials view completes the step"
    );
    assert_eq!(
        plan(
            open.perform
                .as_ref()
                .expect("the step opening the Trials view has a recipe")
        ),
        Ok(vec![
            Atom::InspectorTab(InspectorTab::History.index()),
            Atom::HistoryView(HistoryView::Trials),
        ]),
        "Do It For Me opens the History tab on the Trials view"
    );
}

/// The Keep Trials lesson runs on the web without the library: keeping a trial waits for the
/// event, the crown step wants Crown Main at 36 degrees, the Trials step needs the History tab
/// on the Trials view and its recipe opens that view, restoring waits for the restore event on
/// the template's own angles, and setting a trial as the Baseline waits for the Baseline event.
#[test]
fn the_trials_lesson_goals_on_the_web() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("solving-trials", WebLibrary::Unavailable)
        .expect("the Keep Trials lesson is offered without the library");
    assert_eq!(guide.steps.len(), 7);
    let StartingState::Template(card) = guide.starting_state else {
        panic!("the Keep Trials lesson starts from a template");
    };
    assert_eq!(card, 5, "the lesson starts on the Rich Teaching Design");
    let template_index = i32::try_from(card).expect("a gallery card index");
    let mut session =
        EditorSession::from_template(lesson_start_spec(template_index), template_index);
    let facts = UiFacts::default();
    let no_events: &[String] = &[];

    let keep = &guide.steps[0];
    assert_eq!(keep.title, "Keep a trial");
    assert!(
        !goal_is_met(keep, Some(&session.design), &facts, no_events),
        "no trial has been kept yet"
    );
    assert!(
        goal_is_met(
            keep,
            Some(&session.design),
            &facts,
            &[TRIAL_KEPT.to_owned()]
        ),
        "a trial kept completes the first step"
    );

    let crown = &guide.steps[1];
    assert_eq!(crown.title, "Change the crown");
    assert!(
        !goal_is_met(crown, Some(&session.design), &facts, no_events),
        "the template's Crown Main is not at 36 degrees"
    );
    let crown_row =
        tier_position(&session.design, "Crown Main").expect("the template has a Crown Main tier");
    session
        .set_tier_angle_from_text(crown_row, "36")
        .expect("the crown angle reads");
    assert!(
        goal_is_met(crown, Some(&session.design), &facts, no_events),
        "Crown Main at 36 degrees completes the crown step"
    );

    let open = &guide.steps[3];
    assert_eq!(open.title, "Open the Trials view");
    let trials_view = trials_view_facts();
    assert_open_trials_view_step(open, &session);

    let restore = &guide.steps[4];
    assert_eq!(restore.title, "Restore the first trial");
    let restored = [TRIAL_RESTORED.to_owned()];
    assert!(
        !goal_is_met(restore, Some(&session.design), &trials_view, &restored),
        "the restore event does not complete the step while the crown is still at 36 degrees"
    );
    let start = EditorSession::from_template(lesson_start_spec(template_index), template_index);
    assert!(
        goal_is_met(restore, Some(&start.design), &trials_view, &restored),
        "the restore event on the template's own angles completes the step"
    );

    let baseline = &guide.steps[5];
    assert_eq!(baseline.title, "Make a trial the Baseline");
    assert!(
        !goal_is_met(baseline, Some(&start.design), &trials_view, no_events),
        "no Baseline has been set from a trial yet"
    );
    assert!(
        goal_is_met(
            baseline,
            Some(&start.design),
            &trials_view,
            &[SNAPSHOT_TAKEN.to_owned()]
        ),
        "a Baseline set from a trial completes the step"
    );
}
