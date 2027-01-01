//! The activity chips of the status strip and the one message it shows.

use pleochroma_cut_ui_units::{
    AccessibleRole, ActivityItem, ActivityModel, Calls, EditorModel, EditorStatusStripUnit,
    EditorTierItem, SolverState, click, click_at, exists, exists_id, find, find_id, holds_focus,
    keys, on_ui_thread, pump,
};
use slint::{
    ComponentHandle, LogicalPosition, Model, ModelRc, VecModel,
    platform::{PointerEventButton, WindowEvent},
};
use std::rc::Rc;

const CANCEL: &str = "Cancel Solving... (12 tiers)";
const MESSAGE: &str = "EditorStatusStrip::strip-msg-touch";
const WARNINGS: &str = "2 manufacturability warnings";

/// A strip over a solved design of one tier and 57 facets.
fn solved_strip() -> EditorStatusStripUnit {
    let ui = EditorStatusStripUnit::new().expect("the status strip unit is built");
    let model = ui.global::<EditorModel>();
    model.set_tiers(ModelRc::new(VecModel::from(vec![EditorTierItem::default()])));
    model.set_facet_count(57);
    model.set_solve_state(SolverState::Solved);
    pump(0);
    ui
}

/// The message as a screen reader hears it.
fn spoken(ui: &EditorStatusStripUnit) -> String {
    pump(0);
    find_id(ui, MESSAGE)
        .accessible_label()
        .map_or_default(|label| label.to_string())
}

#[test]
fn the_strip_shows_the_most_important_message() {
    on_ui_thread(|| {
        let ui = solved_strip();
        let model = ui.global::<EditorModel>();
        assert_eq!(spoken(&ui), "Nothing to report.");
        model.set_status_text("Closed solid, volume 1.2".into());
        assert_eq!(spoken(&ui), "Closed solid, volume 1.2");
        drop(find(&ui, AccessibleRole::Text, "Closed solid"));
        model.set_material_suggestion_text("Set material to Quartz?".into());
        assert_eq!(spoken(&ui), "Set material to Quartz?");
        model.set_preform_fit_warning("Too deep".into());
        assert_eq!(spoken(&ui), "Too deep");
        model.set_manufacturability_warning_count(2);
        assert_eq!(spoken(&ui), WARNINGS);
        model.set_deep_solve_status("Deep Solve: not accepted".into());
        model.set_deep_solve_status_is_problem(true);
        model.set_deep_solve_end_is_current(true);
        assert_eq!(spoken(&ui), "Deep Solve: not accepted");
        model.set_status_text("Not solved -- click Solve".into());
        model.set_status_is_problem(true);
        assert_eq!(spoken(&ui), "Not solved -- click Solve");

        let activities = ui.global::<ActivityModel>();
        activities.set_activities(ModelRc::new(VecModel::from(vec![ActivityItem {
            id: 1,
            label: "Solving...".into(),
            progress: -1.0,
            ..ActivityItem::default()
        }])));
        model.set_solve_running(true);
        pump(0);
        assert!(!exists_id(&ui, MESSAGE), "the chip speaks for the solve");
        activities.set_activities(ModelRc::default());
        assert_eq!(spoken(&ui), "Not solved -- click Solve");
    });
}

#[test]
fn a_deep_solve_verdict_counts_only_while_it_is_true() {
    on_ui_thread(|| {
        let ui = solved_strip();
        let model = ui.global::<EditorModel>();
        model.set_status_text("Closed solid, volume 1.2".into());
        model.set_manufacturability_warning_count(2);
        for (current, status, shown) in [
            (true, "Deep Solve: accepted", "Deep Solve: accepted"),
            (false, "Deep Solve: accepted", WARNINGS),
            (false, "Deep Solve could not run: no anchor.", WARNINGS),
            (true, "", WARNINGS),
        ] {
            model.set_deep_solve_end_is_current(current);
            model.set_deep_solve_status(status.into());
            assert_eq!(spoken(&ui), shown, "{current} {status:?}");
        }
    });
}

#[test]
fn the_short_text_is_for_a_closed_solid_only() {
    on_ui_thread(|| {
        let ui = solved_strip();
        let model = ui.global::<EditorModel>();
        model.set_tiers(ModelRc::default());
        model.set_status_text("Preform only. Add tiers.".into());
        assert_eq!(spoken(&ui), "Preform only. Add tiers.");
        drop(find(&ui, AccessibleRole::Text, "Preform only. Add tiers."));

        model.set_tiers(ModelRc::new(VecModel::from(vec![EditorTierItem::default()])));
        model.set_status_text("Closed solid, volume 1.2".into());
        assert_eq!(spoken(&ui), "Closed solid, volume 1.2");
        drop(find(&ui, AccessibleRole::Text, "Closed solid"));
    });
}

#[test]
fn details_says_whether_it_is_open() {
    on_ui_thread(|| {
        let ui = solved_strip();
        let details = || find(&ui, AccessibleRole::Button, "Details");
        assert_eq!(details().accessible_expanded(), Some(false));
        click(&details());
        pump(600);
        assert_eq!(details().accessible_expanded(), Some(true));
        click_at(&ui, 5.0, 5.0);
        pump(600);
        assert_eq!(details().accessible_expanded(), Some(false));
    });
}

/// What the solver segment of the strip says, for the word `word`.
fn solver_sentence(ui: &EditorStatusStripUnit, word: &str) -> Option<String> {
    let label = format!("Solver State: {word}, 1 tier");
    find(ui, AccessibleRole::Text, &label)
        .accessible_description()
        .map(|text| text.to_string())
}

#[test]
fn every_solver_state_has_its_word_on_the_strip() {
    const SOLVED: &str = "The tier table and the picture match the design as it is now.";
    on_ui_thread(|| {
        let ui = EditorStatusStripUnit::new().expect("the status strip unit is built");
        let model = ui.global::<EditorModel>();
        model.set_tiers(ModelRc::new(VecModel::from(vec![EditorTierItem::default()])));
        model.set_facet_count(57);
        pump(0);
        assert_eq!(solver_sentence(&ui, "Solved").as_deref(), Some(SOLVED));
        model.set_status_text("Closed solid, volume 1.2".into());
        for (state, word, sentence) in [
            (
                SolverState::Solving,
                "Solving",
                "A solve is running. The tier table and the picture update when it finishes.",
            ),
            (
                SolverState::Stale,
                "Stale",
                "The design changed since the last solve, so the tier table and the picture may be out of date. Press Solve (F5).",
            ),
            (
                SolverState::Failed,
                "Failed",
                "The last solve did not give a valid stone. Details says why.",
            ),
            (SolverState::Solved, "Solved", SOLVED),
        ] {
            model.set_solve_state(state);
            pump(0);
            assert_eq!(solver_sentence(&ui, word).as_deref(), Some(sentence), "{state:?}");
            let short = exists(&ui, "Closed solid");
            assert_eq!(short, state == SolverState::Solved, "{state:?}");
        }
    });
}

/// Writes another progress fraction into the only row, in place.
fn set_progress(rows: &VecModel<ActivityItem>, progress: f32) {
    let row = rows.row_data(0).expect("the row is there");
    rows.set_row_data(0, ActivityItem { progress, ..row });
}

/// With a model that is changed in place, the Cancel of a chip keeps the keyboard and a held
/// press.
#[test]
fn a_chip_keeps_its_button_while_its_row_changes() {
    on_ui_thread(|| {
        let ui = EditorStatusStripUnit::new().expect("the status strip unit is built");
        let model = ui.global::<ActivityModel>();
        let calls = Calls::default();
        model.on_cancel(calls.sink());
        let rows = Rc::new(VecModel::from(vec![ActivityItem {
            id: 7,
            kind: "solve".into(),
            label: "Solving... (12 tiers)".into(),
            progress: -1.0,
            cancellable: true,
            started_ms: 0,
        }]));
        model.set_activities(ModelRc::from(rows.clone()));
        pump(0);

        let reached = (0..20).any(|_| {
            keys(&ui, "Tab");
            holds_focus(&ui, "ActivityChip::cancel_touch")
        });
        assert!(reached, "Tab reaches the chip's Cancel");

        model.set_now_ms(3000);
        set_progress(&rows, 0.5);
        pump(600);
        assert!(holds_focus(&ui, "ActivityChip::cancel_touch"));
        keys(&ui, "Space");
        assert_eq!(calls.take(), [7]);

        let cancel = find(&ui, AccessibleRole::Button, CANCEL);
        let (origin, size) = (cancel.absolute_position(), cancel.size());
        let position =
            LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
        let button = PointerEventButton::Left;
        ui.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        set_progress(&rows, 0.6);
        pump(0);
        ui.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        assert_eq!(calls.take(), [7]);

        rows.remove(0);
        pump(0);
        assert!(!exists(&ui, CANCEL));
    });
}
