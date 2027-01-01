//! The reason every greyed-out button of the Angle Sweep dialog gives, and which clicks and
//! keys close the dialog.

use super::{button, model_of, pairs_on_the_map, rows_in_the_table};
use crate::sweep_unit::sweep_dialog;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, SweepDialogUnit, SweepModel, click, click_at, find, keys, on_ui_thread,
    pump,
};
use slint::{ComponentHandle as _, SharedString};

const USE_HINT: &str =
    "Make the selected angle the tier's angle. It is one change, and Undo takes it back.";
const USE_PAIR_HINT: &str = "Make the selected pair the angles of the two tiers. It is one change, and Undo takes it back.";
const REFINE_HINT: &str =
    "Sweep a finer grid around the selected pair, with about the same number of angle pairs.";
const WAIT: &str = "Wait for the sweep to finish, or cancel it.";
const RUN_HINT: &str = "Solve and score every angle in the range, each on a copy of the design. Your design is not changed.";
const STOP_HINT: &str = "Stop the sweep. The angles already finished stay in the table.";
const RUN_PAIRS_HINT: &str = "Solve and score every angle pair in the grid, each on a copy of the design. Your design is not changed.";
const STOP_PAIRS_HINT: &str = "Stop the sweep. The angle pairs already finished stay on the map.";

/// A state of the dialog, set on top of one in which every form can run and every selection
/// can be used.
#[derive(Clone, Copy, Debug)]
enum State {
    Usable,
    Running,
    Stale,
    NotUsable,
    NoPair,
    BadForm,
    Question,
    NoResults,
}

fn dialog_in(mode: i32, state: State) -> SweepDialogUnit {
    let ui = sweep_dialog(mode, 1048, 900);
    let model = ui.global::<SweepModel>();
    model.set_use_label("Use This Angle".into());
    model.set_use_reason("R1".into());
    model.set_use_reason_2d("R2".into());
    model.set_summary_text("Bad range.".into());
    model.set_cells_summary("Too many.".into());
    model.set_form_ok(!matches!(state, State::BadForm));
    model.set_form_ok_2d(!matches!(state, State::BadForm));
    let usable = matches!(state, State::Usable | State::Running);
    model.set_selected_usable(usable);
    model.set_cells_usable(usable);
    model.set_cell_selected(!matches!(state, State::NoPair));
    if !matches!(state, State::NoResults) {
        rows_in_the_table(&model);
        pairs_on_the_map(&model);
        model.set_readout_items(model_of(Vec::<SharedString>::new()));
    }
    match state {
        State::Running => model.set_running(true),
        State::Stale => {
            model.set_stale_text("S1".into());
            model.set_stale_text_2d("S2".into());
        }
        State::Question => model.set_confirm_tilt_text("Run it?".into()),
        _ => {}
    }
    pump(600);
    ui
}

fn check(mode: i32, state: State, label: &str, enabled: bool, description: &str) {
    let ui = dialog_in(mode, state);
    assert_eq!(
        button(&ui, label),
        (Some(enabled), description.to_owned()),
        "{label} {state:?}"
    );
}

#[test]
fn the_greyed_buttons_of_the_sweep_give_the_right_reason() {
    on_ui_thread(|| {
        let use_one = "Use This Angle";
        check(0, State::Running, use_one, false, WAIT);
        check(0, State::Stale, use_one, false, "S1");
        check(0, State::NotUsable, use_one, false, "R1");
        check(0, State::Usable, use_one, true, USE_HINT);

        let use_pair = "Use These Angles";
        check(1, State::Running, use_pair, false, WAIT);
        check(1, State::Stale, use_pair, false, "S2");
        check(1, State::NotUsable, use_pair, false, "R2");
        check(1, State::Usable, use_pair, true, USE_PAIR_HINT);

        let refine = "Refine Around This";
        let no_pair = "Select an angle pair on the map first.";
        check(1, State::Running, refine, false, WAIT);
        check(1, State::Stale, refine, false, "S2");
        check(1, State::NoPair, refine, false, no_pair);
        check(1, State::Usable, refine, true, REFINE_HINT);

        check(
            0,
            State::BadForm,
            "Run Sweep",
            false,
            "Cannot run yet: Bad range.",
        );
        check(0, State::Usable, "Run Sweep", true, RUN_HINT);
        check(0, State::Running, "Cancel", true, STOP_HINT);

        let answer = "Answer the question below first.";
        check(1, State::Question, "Run", false, answer);
        check(1, State::BadForm, "Run", false, "Cannot run yet: Too many.");
        check(1, State::Usable, "Run", true, RUN_PAIRS_HINT);
        check(1, State::Running, "Cancel", true, STOP_PAIRS_HINT);

        for mode in [0, 1] {
            let copy = "Run a sweep first: there is nothing to copy yet.";
            let save = "Run a sweep first: there is nothing to save yet.";
            check(mode, State::NoResults, "Copy CSV", false, copy);
            check(mode, State::NoResults, "Save CSV...", false, save);
        }
    });
}

#[test]
fn a_click_beside_the_sweep_closes_only_an_empty_dialog() {
    on_ui_thread(|| {
        let open = |running: bool, one: bool, two: bool, mode: i32| {
            let ui = sweep_dialog(mode, 1048, 700);
            let model = ui.global::<SweepModel>();
            model.set_running(running);
            if one {
                rows_in_the_table(&model);
            }
            if two {
                pairs_on_the_map(&model);
            }
            let closed = Calls::<()>::default();
            let sink = closed.sink();
            model.on_close_dialog(move || sink(()));
            pump(600);
            (ui, closed)
        };
        for (running, one, two, mode, expected) in [
            (false, false, false, 0, 1),
            (true, false, false, 0, 0),
            (false, true, false, 0, 0),
            (false, true, false, 1, 0),
            (false, false, true, 1, 0),
            (false, false, true, 0, 0),
        ] {
            let (ui, closed) = open(running, one, two, mode);
            click_at(&ui, 5.0, 5.0);
            pump(0);
            assert_eq!(
                closed.take().len(),
                expected,
                "{running} {one} {two} {mode}"
            );
        }

        let (ui, closed) = open(false, true, false, 0);
        keys(&ui, "Escape");
        assert_eq!(closed.take().len(), 1, "Escape");
        let cross = "Close the angle sweep. A sweep that is running is stopped. Escape does the same.";
        for label in [cross, "Close"] {
            pump(600);
            click(&find(&ui, AccessibleRole::Button, label));
            assert_eq!(closed.take().len(), 1, "{label}");
        }
        pump(600);
        click(&find(&ui, AccessibleRole::Text, "Angle Sweep"));
        assert_eq!(closed.take().len(), 0, "the card");
    });
}
