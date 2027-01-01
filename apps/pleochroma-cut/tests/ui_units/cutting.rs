//! The screen of Cutting Mode: what the picture area reports and says, the done button and the
//! keyboard ring.

mod scrolling;
mod step_page;

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, CmChip, CmScheduleRow, CuttingModeModel, CuttingModeScreenUnit,
    HelpModel, Theme, click, exists, find, on_ui_thread, pump,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, platform::Key};

/// What the picture area says before a picture arrived.
const WAITING: &str = "The picture of the stone is still being drawn...";

/// The unit, closed.
fn unit() -> CuttingModeScreenUnit {
    CuttingModeScreenUnit::new().expect("the unit is built")
}

/// Opens the screen on step 1 of `steps` steps with `chips` index chips and no mark.
fn show(ui: &CuttingModeScreenUnit, steps: usize, chips: usize) {
    let model = ui.global::<CuttingModeModel>();
    set_schedule(&model, steps);
    set_chips(&model, chips);
    model.set_step_count(i32::try_from(steps).expect("few steps"));
    model.set_step_index(0);
    model.set_has_previous(false);
    model.set_has_next(steps > 1);
    model.set_open(true);
    pump(100);
}

fn set_schedule(model: &CuttingModeModel<'_>, steps: usize) {
    let schedule: Vec<CmScheduleRow> = (1..=steps)
        .map(|step| CmScheduleRow {
            side: 0,
            code: format!("S{step}").into(),
            angle: "42.00\u{b0}".into(),
            indices: "96".into(),
            state: 0,
        })
        .collect();
    model.set_schedule(ModelRc::new(VecModel::from(schedule)));
}

fn set_chips(model: &CuttingModeModel<'_>, chips: usize) {
    let chips: Vec<CmChip> = (1..=chips)
        .map(|chip| CmChip {
            text: chip.to_string().into(),
            ticked: false,
        })
        .collect();
    model.set_chips(ModelRc::new(VecModel::from(chips)));
}

/// The open screen, 1400 x 900 px.
fn opened(steps: usize, chips: usize) -> CuttingModeScreenUnit {
    let ui = unit();
    show(&ui, steps, chips);
    ui
}

/// Lets the debounce of the size report pass.
fn settle() {
    for _ in 0..4 {
        pump(60);
    }
}

/// The index chips of each of the four steps of [`go`].
const CHIPS: [usize; 4] = [8, 16, 0, 4];

/// What Rust does when the page moves to `step` of the four.
fn go(ui: &CuttingModeScreenUnit, step: usize) {
    let model = ui.global::<CuttingModeModel>();
    model.set_step_index(i32::try_from(step).expect("few steps"));
    model.set_has_previous(step > 0);
    model.set_has_next(step + 1 < CHIPS.len());
    set_chips(&model, CHIPS[step]);
}

/// Presses one key in the screen's handler.
fn key(model: &CuttingModeModel<'_>, key: Key) {
    model.invoke_handle_key(SharedString::from(key), false);
}

/// Presses one character in the screen's handler.
fn typed(model: &CuttingModeModel<'_>, text: &str, command: bool) {
    model.invoke_handle_key(text.into(), command);
}

/// Presses Tab until the ring rests on `slot`.
fn rest_at(model: &CuttingModeModel<'_>, slot: i32) {
    for _ in 0..40 {
        if model.get_focus_index() == slot {
            return;
        }
        key(model, Key::Tab);
    }
    assert_eq!(model.get_focus_index(), slot);
}

/// The control the ring rests on, by name.
fn ring(ui: &CuttingModeScreenUnit) -> String {
    let model = ui.global::<CuttingModeModel>();
    let slot = model.get_focus_index();
    let steps = i32::try_from(model.get_schedule().row_count()).expect("few steps");
    let base = model.invoke_footer_base();
    match slot {
        -1 => "none".to_owned(),
        0 => "help".to_owned(),
        1 => "close".to_owned(),
        _ if slot < 2 + steps => format!("strip {}", slot - 2),
        _ if slot < base => format!("chip {}", slot - 2 - steps),
        _ => ["previous", "done", "next", "reset"]
            .get(usize::try_from(slot - base).unwrap_or(usize::MAX))
            .map_or_else(|| format!("past the end ({slot})"), |name| (*name).to_owned()),
    }
}

/// Notes every callback of the screen's controls in one list.
fn noted(ui: &CuttingModeScreenUnit) -> Calls<String> {
    let calls = Calls::<String>::default();
    let model = ui.global::<CuttingModeModel>();
    let sink = calls.sink();
    model.on_jump_to(move |step| sink(format!("jump {step}")));
    let sink = calls.sink();
    model.on_chip_clicked(move |chip| sink(format!("chip {chip}")));
    let sink = calls.sink();
    model.on_previous(move || sink("previous".to_owned()));
    let sink = calls.sink();
    model.on_next(move || sink("next".to_owned()));
    let sink = calls.sink();
    model.on_toggle_done(move || sink("toggle".to_owned()));
    let sink = calls.sink();
    model.on_mark_done_and_next(move || sink("mark".to_owned()));
    let sink = calls.sink();
    model.on_closed(move || sink("closed".to_owned()));
    let sink = calls.sink();
    model.on_reset_confirmed(move || sink("reset".to_owned()));
    let sink = calls.sink();
    ui.global::<HelpModel>()
        .on_open_topic(move |_| sink("help".to_owned()));
    calls
}

#[test]
fn the_done_button_says_that_it_saves() {
    on_ui_thread(|| {
        let ui = opened(8, 8);
        let model = ui.global::<CuttingModeModel>();
        let calls = noted(&ui);
        model.set_tier_name("S1".into());
        for (saving, state, has_next, text) in [
            (false, 0, true, "S1 Done \u{b7} Next"),
            (false, 0, false, "S1 Done"),
            (false, 1, true, "Mark Not Done"),
            (true, 0, true, "Saving..."),
            (true, 1, true, "Saving..."),
        ] {
            model.set_saving(saving);
            model.set_step_state(state);
            model.set_has_next(has_next);
            pump(50);
            assert!(exists(&ui, text), "{saving} {state} {has_next}: {text}");
            let name = if state == 1 {
                "Mark Not Done"
            } else {
                "Mark Step Done"
            };
            let button = find(&ui, AccessibleRole::Button, name);
            assert_eq!(button.accessible_enabled(), Some(true), "{text}");
            if saving && state == 0 {
                click(&button);
                assert_eq!(calls.take(), ["mark"]);
            }
        }
    });
}

#[test]
fn the_ring_stays_on_its_button_when_the_step_changes() {
    on_ui_thread(|| {
        let ui = opened(4, 8);
        let model = ui.global::<CuttingModeModel>();
        let calls = noted(&ui);
        let weak = ui.as_weak();
        let step_to = move |step: usize| {
            if let Some(ui) = weak.upgrade() {
                go(&ui, step);
            }
        };
        let step_now = {
            let weak = ui.as_weak();
            move || {
                weak.upgrade().map_or(0, |ui| {
                    usize::try_from(ui.global::<CuttingModeModel>().get_step_index()).unwrap_or(0)
                })
            }
        };
        let (to, now) = (step_to.clone(), step_now.clone());
        model.on_next(move || to(now() + 1));
        let (to, now) = (step_to.clone(), step_now.clone());
        model.on_previous(move || to(now() - 1));
        let to = step_to.clone();
        model.on_jump_to(move |step| to(usize::try_from(step).unwrap_or(0)));
        let marks = Calls::<()>::default();
        let (sink, to, now) = (marks.sink(), step_to, step_now);
        model.on_mark_done_and_next(move || {
            sink(());
            to(now() + 1);
        });
        go(&ui, 0);
        pump(50);

        key(&model, Key::Backtab);
        key(&model, Key::Backtab);
        assert_eq!(ring(&ui), "next");
        key(&model, Key::Backtab);
        assert_eq!(ring(&ui), "done");

        key(&model, Key::RightArrow);
        assert_eq!(ring(&ui), "done", "after the arrow");
        typed(&model, " ", false);
        assert_eq!(ring(&ui), "done", "after Space");
        assert_eq!(marks.take().len(), 1);
        assert_eq!(calls.take(), Vec::<String>::new(), "no chip was ticked");
        model.invoke_jump_to(3);
        pump(50);
        assert_eq!(ring(&ui), "done", "after a jump");
        click(&find(&ui, AccessibleRole::Button, "Previous"));
        pump(50);
        assert_eq!(model.get_step_index(), 2);
        assert_eq!(ring(&ui), "done", "after Previous");
        set_chips(&model, 2);
        pump(50);
        assert_eq!(ring(&ui), "done", "after a rebuild");
    });
}

#[test]
fn a_ring_on_a_chip_or_a_step_stays_in_its_group() {
    on_ui_thread(|| {
        let ui = opened(4, 8);
        let model = ui.global::<CuttingModeModel>();
        go(&ui, 0);
        rest_at(&model, 13);
        assert_eq!(ring(&ui), "chip 7");
        for (step, slot) in [(1, 13), (0, 13), (3, 9)] {
            go(&ui, step);
            assert_eq!(model.get_focus_index(), slot, "step {step}");
        }
        go(&ui, 2);
        assert_eq!(model.get_focus_index(), model.invoke_footer_base() + 1);

        rest_at(&model, 5);
        assert_eq!(ring(&ui), "strip 3");
        set_schedule(&model, 2);
        pump(50);
        assert_eq!(model.get_focus_index(), 3);
        set_schedule(&model, 0);
        pump(50);
        assert_eq!(model.get_focus_index(), -1);
    });
}

#[test]
fn tab_visits_every_control_and_skips_a_greyed_one() {
    on_ui_thread(|| {
        let ui = opened(3, 2);
        let model = ui.global::<CuttingModeModel>();
        let walk = |presses: usize, with: Key| {
            (0..presses)
                .map(|_| {
                    model.invoke_handle_key(SharedString::from(with), false);
                    model.get_focus_index()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(walk(11, Key::Tab), [0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 0]);
        assert_eq!(walk(11, Key::Backtab), [10, 9, 8, 6, 5, 4, 3, 2, 1, 0, 10]);
        model.set_has_next(false);
        assert_eq!(walk(9, Key::Tab), [0, 1, 2, 3, 4, 5, 6, 8, 10]);
    });
}

#[test]
fn the_focused_control_does_its_own_action_once() {
    on_ui_thread(|| {
        let ui = opened(3, 2);
        let model = ui.global::<CuttingModeModel>();
        let calls = noted(&ui);
        model.set_has_previous(true);
        for (slot, state, done) in [
            (0, 0, "help"),
            (2, 0, "jump 0"),
            (3, 0, "jump 1"),
            (4, 0, "jump 2"),
            (5, 0, "chip 0"),
            (6, 0, "chip 1"),
            (7, 0, "previous"),
            (8, 0, "mark"),
            (8, 1, "toggle"),
            (9, 0, "next"),
            (1, 0, "closed"),
        ] {
            model.set_step_state(state);
            rest_at(&model, slot);
            key(&model, Key::Return);
            assert_eq!(calls.take(), [done], "slot {slot}");
        }
        assert!(!model.get_open());
        assert_eq!(model.get_focus_index(), -1);

        model.set_open(true);
        pump(50);
        rest_at(&model, 10);
        key(&model, Key::Return);
        assert!(model.get_confirm_reset());
        assert_eq!(model.get_focus_index(), 1);
        key(&model, Key::Escape);

        key(&model, Key::Return);
        assert_eq!(calls.take(), Vec::<String>::new(), "Return with no ring");
        typed(&model, " ", false);
        assert_eq!(calls.take(), ["mark"], "Space with no ring");

        typed(&model, "d", true);
        model.set_busy(true);
        typed(&model, "d", false);
        key(&model, Key::Tab);
        assert_eq!(model.get_focus_index(), -1);
        assert_eq!(calls.take(), Vec::<String>::new());
        key(&model, Key::Escape);
        assert!(!model.get_open());
        assert_eq!(calls.take(), ["closed"]);
        typed(&model, "d", false);
        assert_eq!(calls.take(), Vec::<String>::new());
    });
}

/// Opens the reset question with a click.
fn ask_by_mouse(ui: &CuttingModeScreenUnit) {
    click(&find(ui, AccessibleRole::Button, "Reset Progress"));
    pump(50);
    assert!(ui.global::<CuttingModeModel>().get_confirm_reset());
}

/// Clicks one of the two answers.
fn answer_by_mouse(ui: &CuttingModeScreenUnit, name: &str) {
    click(&find(ui, AccessibleRole::Button, name));
    pump(50);
    assert!(!ui.global::<CuttingModeModel>().get_confirm_reset());
}

/// The question asked and answered with the keyboard and the mouse.
fn the_question_takes_keys_and_clicks(ui: &CuttingModeScreenUnit, calls: &Calls<String>) {
    let model = ui.global::<CuttingModeModel>();
    let seen = || (model.get_confirm_reset(), model.get_focus_index());
    rest_at(&model, 10);
    key(&model, Key::Return);
    assert_eq!(seen(), (true, 1));
    key(&model, Key::Tab);
    assert_eq!(seen(), (true, 0));
    key(&model, Key::Backtab);
    assert_eq!(seen(), (true, 1));
    key(&model, Key::Escape);
    assert_eq!(seen(), (false, -1));
    assert!(model.get_open());

    pump(50);
    ask_by_mouse(ui);
    assert_eq!(seen(), (true, -1));
    key(&model, Key::Return);
    assert_eq!(seen(), (true, -1));
    assert_eq!(calls.take(), Vec::<String>::new());
    key(&model, Key::Tab);
    key(&model, Key::Return);
    assert_eq!(calls.take(), ["reset"]);
    assert_eq!(seen(), (false, -1));

    pump(50);
    ask_by_mouse(ui);
    answer_by_mouse(ui, "Keep My Marks");
    assert_eq!(calls.take(), Vec::<String>::new());
    ask_by_mouse(ui);
    answer_by_mouse(ui, "Reset");
    assert_eq!(calls.take(), ["reset"]);
}

#[test]
fn the_reset_question_is_asked_and_answered_in_one_place() {
    on_ui_thread(|| {
        let ui = opened(3, 2);
        let model = ui.global::<CuttingModeModel>();
        let calls = noted(&ui);
        the_question_takes_keys_and_clicks(&ui, &calls);

        ask_by_mouse(&ui);
        key(&model, Key::Tab);
        set_chips(&model, 4);
        model.set_step_index(1);
        pump(50);
        typed(&model, "d", false);
        assert_eq!(model.get_focus_index(), 0);
        assert_eq!(calls.take(), Vec::<String>::new());

        key(&model, Key::Escape);
        rest_at(&model, 5);
        model.set_confirm_reset(true);
        assert_eq!(model.get_focus_index(), -1);
        model.set_confirm_reset(false);
        assert_eq!(model.get_focus_index(), 5);

        rest_at(&model, model.invoke_footer_base() + 3);
        key(&model, Key::Return);
        model.set_confirm_reset(false);
        assert_eq!(model.get_focus_index(), -1);
    });
}

#[test]
fn the_screen_leaves_the_reason_to_rust() {
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<CuttingModeModel>();
        let asked = Calls::<()>::default();
        let sink = asked.sink();
        model.on_open_requested(move || sink(()));
        let closed = Calls::<()>::default();
        let sink = closed.sink();
        model.on_closed(move || sink(()));
        model.set_error("old".into());

        model.invoke_open_cutting_mode();
        pump(100);
        assert!(model.get_open() && model.get_busy() && !model.get_confirm_reset());
        assert_eq!(model.get_error(), "");
        assert_eq!(asked.take().len(), 1);
        assert!(exists(&ui, "Getting the cutting steps ready..."));

        model.invoke_open_cutting_mode();
        assert_eq!(asked.take(), [] as [(); 0]);

        model.invoke_close();
        assert_eq!(closed.take().len(), 1);
        assert!(!model.get_open() && !model.get_busy());

        model.invoke_close();
        assert_eq!(closed.take(), [] as [(); 0]);
    });
}

#[test]
fn the_picture_reports_its_size_once_per_change() {
    on_ui_thread(|| {
        let ui = unit();
        let sizes = Calls::default();
        let sink = sizes.sink();
        ui.global::<CuttingModeModel>()
            .on_stone_resized(move |width, height| sink((width, height)));
        show(&ui, 8, 8);
        // From here on the wheel stands beside the stone at both sizes. Below about 1400 px it
        // stands under it, and a wider window would narrow the picture.
        pleochroma_cut_ui_units::resize!(ui, 1520.0, 900.0);

        settle();
        let first: Vec<(f32, f32)> = sizes.take();
        assert_eq!(first.len(), 1, "{first:?}");
        let (width, height) = first[0];
        assert!(width > 8.0 && height > 8.0, "{width} x {height}");

        settle();
        settle();
        assert_eq!(sizes.take(), Vec::new(), "at rest");

        pleochroma_cut_ui_units::resize!(ui, 1700.0, 1200.0);
        settle();
        let grown = sizes.take();
        assert_eq!(grown.len(), 1, "{grown:?}");
        assert!(grown[0].0 > width && grown[0].1 > height, "{grown:?}");

        ui.global::<Theme>().set_high_contrast(true);
        settle();
        assert_eq!(sizes.take(), grown, "the theme asks again");
    });
}

#[test]
fn the_orientation_stands_under_its_own_heading() {
    on_ui_thread(|| {
        let ui = opened(4, 8);
        let model = ui.global::<CuttingModeModel>();
        let shown = |text: &str| exists(&ui, text);
        for (orientation, note) in [
            ("Orient the rough.", ""),
            ("", "mine"),
            ("Orient the rough.", "mine"),
            ("", ""),
        ] {
            model.set_orientation_text(orientation.into());
            model.set_notes_text(note.into());
            pump(0);
            assert_eq!(
                (shown("Orientation"), shown("Your Note")),
                (!orientation.is_empty(), !note.is_empty()),
                "{orientation:?} {note:?}"
            );
            for text in [orientation, note] {
                assert!(text.is_empty() || shown(text), "{text}");
            }
            if !orientation.is_empty() && !note.is_empty() {
                let top = |label: &str| {
                    find(&ui, AccessibleRole::Text, label).absolute_position().y
                };
                assert!(top("Orientation") > top("Your Note"));
            }
        }
    });
}

#[test]
fn the_picture_area_says_what_is_missing() {
    on_ui_thread(|| {
        let ui = opened(8, 8);
        let model = ui.global::<CuttingModeModel>();
        let problem = "No room for the picture.";
        for (drawn, text, waiting, explained) in [
            (false, "", true, false),
            (true, "", false, false),
            (false, problem, false, true),
            (true, problem, false, true),
        ] {
            model.set_stone_drawn(drawn);
            model.set_stone_problem(text.into());
            pump(0);
            assert_eq!(
                (exists(&ui, WAITING), exists(&ui, problem)),
                (waiting, explained),
                "drawn {drawn}, problem {text:?}"
            );
        }
    });
}
