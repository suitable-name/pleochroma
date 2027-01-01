//! The Tune view: a click, the keys and the two small buttons of the tier list name a row by its
//! identity, a text typed in the angle box outlives a rebuild of the view, and the keyboard
//! stays where the cutter put it.

use crate::drafts::answer_drafts;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, GuideModel, PreferencesModel, TuneModel, TuneTabUnit,
    TuneTierRow, TypedDrafts, click, exists, find, focus_path, holds_focus, keyboard_is_held, keys,
    on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;

/// A free tier row of identity `id`.
fn row(id: &str, code: &str, name: &str, selected: bool) -> TuneTierRow {
    TuneTierRow {
        id: id.into(),
        code: code.into(),
        name: name.into(),
        angle: "41.00\u{b0}".into(),
        selectable: true,
        selected,
        can_up: true,
        can_down: true,
        ..TuneTierRow::default()
    }
}

/// The accessible label of the row of `code` and `name`.
fn label(code: &str, name: &str) -> String {
    format!("{code} {name}, 41.00\u{b0}")
}

/// Whether a tier row holds the keyboard.
fn on_row(ui: &TuneTabUnit) -> bool {
    focus_path(ui)
        .iter()
        .any(|name| name.contains("row-focus") || name.contains("row_focus"))
}

/// The text the angle box shows.
fn shown_angle(ui: &TuneTabUnit) -> Option<SharedString> {
    find(ui, AccessibleRole::TextInput, "Tune Angle").accessible_value()
}

/// Selects the angle box's text and types `text` over it.
fn overtype(ui: &TuneTabUnit, text: &str) {
    keys(ui, "Ctrl+A");
    type_text(ui, text);
    pump(0);
}

#[test]
fn a_typed_tune_angle_survives_a_rebuild_and_shows_why_it_was_refused() {
    on_ui_thread(|| {
        const DRAFT: &str = "tune-angle:3:flat:6";
        const REASON: &str = "An angle of 999 is too steep.";
        let ui = TuneTabUnit::new().expect("the unit builds");
        let drafts = answer_drafts(&ui);
        let model = ui.global::<TuneModel>();
        model.set_tier_id("3:flat:6".into());
        model.set_angle_text("41.00".into());
        model.set_has_selection(true);
        let weak = ui.as_weak();
        drafts.on_saved(DRAFT, move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.global::<TuneModel>().set_angle_text("43.10".into());
            }
        });
        pump(0);

        // A rebuild of the view that leaves this tier's angle alone.
        click(&find(&ui, AccessibleRole::TextInput, "Tune Angle"));
        overtype(&ui, "43.1");
        model.set_angle_text("41.00".into());
        model.set_title("PAVILION MAIN (P1) 41.00\u{b0}".into());
        model.set_tiers(ModelRc::new(VecModel::from(vec![row(
            "3:flat:6",
            "P1",
            "Pavilion Main",
            true,
        )])));
        model.set_figure_index(2);
        pump(0);
        assert_eq!(shown_angle(&ui), Some("43.1".into()));

        keys(&ui, "Return");
        pump(0);
        assert_eq!(drafts.take_commits(), [(DRAFT.to_owned(), true)]);
        assert_eq!(shown_angle(&ui), Some("43.10".into()));

        // A later angle of the design ends the typed text.
        overtype(&ui, "44");
        model.set_angle_text("41.10".into());
        pump(0);
        assert_eq!(shown_angle(&ui), Some("41.10".into()));
        let followed = drafts.followed.take();
        assert!(followed.contains(&(DRAFT.to_owned(), "41.10".to_owned())));

        drafts.refuse(DRAFT, REASON);
        overtype(&ui, "999");
        keys(&ui, "Return");
        pump(0);
        assert!(exists(&ui, REASON), "the reason stands under the box");
        assert_eq!(shown_angle(&ui), Some("999".into()));

        model.set_angle_text("41.20".into());
        pump(0);
        assert!(!exists(&ui, REASON), "no line without a refused text");
        assert_eq!(shown_angle(&ui), Some("41.20".into()));
    });
}

/// The reason of a sweep that cannot be drawn stands over the open chart and on the greyed
/// Jump to Best.
#[test]
fn the_reason_stands_over_the_chart_and_on_jump_to_best() {
    on_ui_thread(|| {
        const REASON: &str = "Table is flat (a table or a culet), so it has no angle to sweep.";
        let ui = TuneTabUnit::new().expect("the unit builds");
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let model = ui.global::<TuneModel>();
        model.set_has_selection(true);
        model.set_can_jump(false);
        model.set_jump_reason(REASON.into());
        model.set_sweep_note(REASON.into());
        pump(0);

        let jump = || find(&ui, AccessibleRole::Button, "Jump to Best");
        assert!(!exists(&ui, REASON), "the folded sweep draws no note");
        assert_eq!(jump().accessible_enabled(), Some(false));
        assert_eq!(jump().accessible_description(), Some(REASON.into()));

        click(&find(&ui, AccessibleRole::Button, "Show sweep"));
        pump(0);
        assert!(exists(&ui, REASON));

        model.set_jump_reason("".into());
        model.set_sweep_note("".into());
        model.set_can_jump(true);
        pump(0);
        assert!(!exists(&ui, REASON));
        assert!(
            jump()
                .accessible_description()
                .is_some_and(|text| text.starts_with("Set the best angle"))
        );
    });
}

#[test]
fn the_two_combos_of_tune_explain_themselves() {
    on_ui_thread(|| {
        let ui = TuneTabUnit::new().expect("the unit builds");
        let model = ui.global::<TuneModel>();
        let names = |first: &str, second: &str| {
            ModelRc::new(VecModel::from(vec![
                SharedString::from(first),
                SharedString::from(second),
            ]))
        };
        model.set_has_selection(true);
        model.set_pair_names(names("None", "C1"));
        model.set_figure_names(names("Fire", "Return"));
        pump(0);
        for (label, sentence, width) in [
            (
                "Pair With",
                "Choose a second tier. The Angle Sweep opens with both.",
                170.0_f32,
            ),
            (
                "Tune Objective",
                "The figure the best angle and the plateau are scored on.",
                120.0,
            ),
        ] {
            let combo = find(&ui, AccessibleRole::Combobox, label);
            assert_eq!(
                combo.accessible_description().as_deref(),
                Some(sentence),
                "{label}"
            );
            assert!((combo.size().width - width).abs() < 0.5, "{label}");
        }
    });
}

#[test]
fn the_tune_controls_need_no_interface_flag() {
    on_ui_thread(|| {
        let ui = TuneTabUnit::new().expect("the unit builds");
        let model = ui.global::<TuneModel>();
        model.set_has_selection(true);
        model.set_tiers(ModelRc::new(VecModel::from(vec![row(
            "3:flat:6",
            "P1",
            "Pavilion Main",
            true,
        )])));
        for simple in [false, true] {
            ui.global::<PreferencesModel>().set_simple_mode(simple);
            pump(0);
            for label in ["Up", "Dn", "Jump to Best"] {
                assert!(
                    exists(&ui, label),
                    "{label} is missing with simple_mode {simple}"
                );
            }
            for label in ["Pair With", "Tune Objective"] {
                drop(find(&ui, AccessibleRole::Combobox, label));
            }
            assert!(!exists(
                &ui,
                "Some advanced settings are in use. Switch to Advanced to see them."
            ));
        }
    });
}

#[test]
fn the_row_with_the_keyboard_keeps_it_through_a_nudge() {
    on_ui_thread(|| {
        const NUDGED: &str = "P1 Pavilion Main, 41.10\u{b0}";
        let ui = TuneTabUnit::new().expect("the unit builds");
        let rows = Rc::new(VecModel::from(vec![
            row("3:flat:3", "C1", "Crown Main", false),
            row("3:flat:6", "P1", "Pavilion Main", true),
            row("3:flat:4", "C2", "Upper Girdle", false),
        ]));
        ui.global::<TuneModel>()
            .set_tiers(ModelRc::from(Rc::clone(&rows)));
        pump(0);
        for _ in 0..20 {
            keys(&ui, "Tab");
            if on_row(&ui) {
                break;
            }
        }
        assert!(on_row(&ui), "the picked row takes the keyboard");

        let mut nudged = rows.row_data(1).expect("the picked row");
        nudged.angle = "41.10\u{b0}".into();
        rows.set_row_data(1, nudged);
        pump(0);
        assert!(exists(&ui, NUDGED));
        assert!(keyboard_is_held(&ui));

        // A move takes the row out and puts it in again.
        keys(&ui, "Alt+Up");
        let moved = rows.remove(1);
        rows.insert(0, moved);
        pump(0);
        assert!(exists(&ui, NUDGED));
        assert!(keyboard_is_held(&ui));
    });
}

#[test]
fn the_tune_list_names_its_tiers_by_identity() {
    on_ui_thread(|| {
        let ui = TuneTabUnit::new().expect("the unit builds");
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let rows = Rc::new(VecModel::from(vec![
            row("3:flat:6", "P1", "Pavilion Main", false),
            row("3:flat:3", "C1", "Crown Main", true),
            row("3:flat:4", "C2", "Upper Girdle", false),
        ]));
        let model = ui.global::<TuneModel>();
        model.set_tiers(ModelRc::from(Rc::clone(&rows)));

        let picked = Calls::<SharedString>::default();
        model.on_select_tier(picked.sink());
        let stepped = Calls::<(SharedString, i32)>::default();
        let sink = stepped.sink();
        model.on_step_tier(move |id, delta| {
            sink((id, delta));
            false
        });
        let moved = Calls::<(SharedString, i32)>::default();
        let sink = moved.sink();
        model.on_move_tier(move |id, direction| sink((id, direction)));
        pump(0);

        click(&find(
            &ui,
            AccessibleRole::ListItem,
            &label("P1", "Pavilion Main"),
        ));
        assert_eq!(picked.take(), [SharedString::from("3:flat:6")]);

        // Only the picked row is a Tab stop.
        for _ in 0..20 {
            keys(&ui, "Tab");
            if on_row(&ui) {
                break;
            }
        }
        assert!(on_row(&ui), "the picked row takes the keyboard");

        let second = |delta: i32| (SharedString::from("3:flat:3"), delta);
        keys(&ui, "Down");
        keys(&ui, "Up");
        assert_eq!(stepped.take(), [second(1), second(-1)]);
        keys(&ui, "Alt+Up");
        keys(&ui, "Alt+Down");
        click(&find(&ui, AccessibleRole::Button, "Up"));
        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Dn"));
        assert_eq!(moved.take(), [second(-1), second(1), second(-1), second(1)]);

        let mut ends = rows.row_data(1).expect("the picked row");
        ends.can_up = false;
        ends.can_down = false;
        rows.set_row_data(1, ends);
        pump(0);
        for _ in 0..20 {
            if on_row(&ui) {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(on_row(&ui), "the picked row takes the keyboard again");
        for chord in ["Alt+Up", "Alt+Down", "Ctrl+Down", "A"] {
            keys(&ui, chord);
        }
        assert_eq!(picked.take(), [] as [SharedString; 0]);
        assert_eq!(stepped.take(), [] as [(SharedString, i32); 0]);
        assert_eq!(moved.take(), [] as [(SharedString, i32); 0]);
    });
}

const ROW: &str = "TuneTierRowView::row-focus";
const NUDGE_UP: &str = "TuneTab::nudge-up-button";
const NEXT_TIER: &str = "TuneTab::next-tier-button";

/// The place of the row of identity `id`.
fn place(rows: &VecModel<TuneTierRow>, id: &str) -> Option<usize> {
    (0..rows.row_count()).find(|&at| rows.row_data(at).is_some_and(|row| row.id.as_str() == id))
}

/// The identity of the picked row.
fn picked_id(rows: &VecModel<TuneTierRow>) -> Option<SharedString> {
    rows.iter().find(|row| row.selected).map(|row| row.id)
}

/// Picks the row of identity `id`, changing only the rows that differ.
fn select(rows: &VecModel<TuneTierRow>, id: &str) {
    for at in 0..rows.row_count() {
        let Some(mut row) = rows.row_data(at) else {
            continue;
        };
        let picked = row.id.as_str() == id;
        if row.selected != picked {
            row.selected = picked;
            rows.set_row_data(at, row);
        }
    }
}

/// Four rows "id-1" to "id-4" with the row at `picked` (from 0) selected, and every button of
/// the picked tier that is read here usable.
fn tune(picked: usize) -> (TuneTabUnit, Rc<VecModel<TuneTierRow>>) {
    let ui = TuneTabUnit::new().expect("the unit builds");
    ui.global::<TypedDrafts>().on_text(|_, saved, _| saved);
    let rows: Vec<TuneTierRow> = (1..=4)
        .map(|n| {
            row(
                &format!("id-{n}"),
                &format!("P{n}"),
                &format!("Tier {n}"),
                n == picked + 1,
            )
        })
        .collect();
    let rows = Rc::new(VecModel::from(rows));
    let model = ui.global::<TuneModel>();
    model.set_tiers(ModelRc::from(Rc::clone(&rows)));
    model.set_has_selection(true);
    model.set_can_next(true);
    pump(0);
    (ui, rows)
}

/// Lets the rows follow the model and their change handlers run.
fn settle(ui: &TuneTabUnit) {
    pump(0);
    assert!(exists(ui, "+0.1"));
    pump(0);
}

fn press(ui: &TuneTabUnit, chord: &str) {
    keys(ui, chord);
    settle(ui);
}

fn tab_to(ui: &TuneTabUnit, id: &str) {
    for _ in 0..60 {
        if holds_focus(ui, id) {
            return;
        }
        press(ui, "Tab");
    }
    assert!(holds_focus(ui, id), "Tab does not reach {id}");
}

/// Answers the arrow keys as the app does and records them.
fn answer_steps(ui: &TuneTabUnit, rows: &Rc<VecModel<TuneTierRow>>) -> Calls<(SharedString, i32)> {
    let steps = Calls::<(SharedString, i32)>::default();
    let sink = steps.sink();
    let rows = Rc::clone(rows);
    ui.global::<TuneModel>().on_step_tier(move |id, delta| {
        sink((id.clone(), delta));
        let next = place(&rows, &id)
            .zip(isize::try_from(delta).ok())
            .and_then(|(at, delta)| at.checked_add_signed(delta))
            .and_then(|at| rows.row_data(at));
        let Some(next) = next else {
            return false;
        };
        select(&rows, &next.id);
        true
    });
    steps
}

fn step(id: &str, delta: i32) -> (SharedString, i32) {
    (id.into(), delta)
}

fn row_of(ui: &TuneTabUnit, n: usize) -> pleochroma_cut_ui_units::ElementHandle {
    let text = label(&format!("P{n}"), &format!("Tier {n}"));
    find(ui, AccessibleRole::ListItem, &text)
}

/// The greyed "Up" and "Dn" say why they are off, and the row behind them gets no click.
#[test]
fn the_tuning_order_buttons_say_why_they_are_off() {
    const UP: &str =
        "Move this tier up the tuning order (Alt+Up). The order is kept for this session.";
    const DOWN: &str =
        "Move this tier down the tuning order (Alt+Down). The order is kept for this session.";
    const FIRST: &str = "This tier is the first in the tuning order.";
    const LAST: &str = "This tier is the last in the tuning order.";
    on_ui_thread(|| {
        for (unlocked, picked, can_up, can_down) in [
            (true, 0, false, true),
            (true, 2, true, false),
            (false, 1, true, true),
        ] {
            let ui = TuneTabUnit::new().expect("the unit builds");
            ui.global::<TypedDrafts>().on_text(|_, saved, _| saved);
            ui.set_unlocked(unlocked);
            let rows: Vec<TuneTierRow> = (1..=3)
                .map(|n| {
                    let mut tier = row(
                        &format!("id-{n}"),
                        &format!("P{n}"),
                        &format!("Tier {n}"),
                        n == picked + 1,
                    );
                    tier.can_up = can_up;
                    tier.can_down = can_down;
                    tier
                })
                .collect();
            let model = ui.global::<TuneModel>();
            model.set_tiers(ModelRc::new(VecModel::from(rows)));
            model.set_has_selection(true);
            let picks = Calls::<SharedString>::default();
            model.on_select_tier(picks.sink());
            let moves = Calls::<(SharedString, i32)>::default();
            let sink = moves.sink();
            model.on_move_tier(move |id, direction| sink((id, direction)));
            pump(600);

            let locked = ui.global::<GuideModel>().get_locked_hint();
            let said = |enabled: bool, hint: &str, reason: &str| {
                if enabled {
                    hint.to_owned()
                } else if unlocked {
                    reason.to_owned()
                } else {
                    locked.to_string()
                }
            };
            for (label, enabled, expected) in [
                ("Up", unlocked && can_up, said(unlocked && can_up, UP, FIRST)),
                ("Dn", unlocked && can_down, said(unlocked && can_down, DOWN, LAST)),
            ] {
                // One button for three tiers: only the picked row shows it. The text drawn
                // in it carries the same label and is no button.
                let shown = ElementHandle::find_by_accessible_label(&ui, label)
                    .filter(|found| found.accessible_role() == Some(AccessibleRole::Button))
                    .count();
                assert_eq!(shown, 1, "{label}");
                let button = find(&ui, AccessibleRole::Button, label);
                assert_eq!(button.accessible_enabled(), Some(enabled), "{label}");
                assert_eq!(
                    button.accessible_description().as_deref(),
                    Some(expected.as_str())
                );
                if !enabled {
                    click(&button);
                    pump(600);
                }
            }
            assert_eq!(picks.take(), [] as [SharedString; 0]);
            assert_eq!(moves.take(), [] as [(SharedString, i32); 0]);
        }
    });
}

#[test]
fn a_tune_button_keeps_the_keyboard() {
    on_ui_thread(|| {
        let (ui, rows) = tune(0);
        let steps = answer_steps(&ui, &rows);
        let model = ui.global::<TuneModel>();
        let nudges = Calls::<f32>::default();
        let sink = nudges.sink();
        let held = Rc::clone(&rows);
        model.on_nudge(move |delta| {
            sink(delta);
            let found = picked_id(&held).and_then(|id| place(&held, &id));
            if let Some((at, mut row)) = found.and_then(|at| Some((at, held.row_data(at)?))) {
                row.angle = "41.10\u{b0}".into();
                held.set_row_data(at, row);
            }
        });
        let held = Rc::clone(&rows);
        model.on_next_tier(move || select(&held, "id-4"));

        tab_to(&ui, ROW);
        press(&ui, "Down");
        assert_eq!(steps.take(), [step("id-1", 1)]);
        tab_to(&ui, NUDGE_UP);
        press(&ui, "Space");
        press(&ui, "Space");
        assert_eq!(nudges.take(), [0.1_f32, 0.1]);
        assert!(holds_focus(&ui, NUDGE_UP));

        tab_to(&ui, NEXT_TIER);
        press(&ui, "Space");
        assert_eq!(picked_id(&rows), Some("id-4".into()));
        assert!(holds_focus(&ui, NEXT_TIER));
    });
}

#[test]
fn the_arrow_keys_walk_the_tune_list() {
    on_ui_thread(|| {
        // Each key reaches the row picked before it.
        let (ui, rows) = tune(0);
        let steps = answer_steps(&ui, &rows);
        tab_to(&ui, ROW);
        for chord in ["Down", "Down", "Up"] {
            press(&ui, chord);
        }
        assert_eq!(
            steps.take(),
            [step("id-1", 1), step("id-2", 1), step("id-3", -1)]
        );

        // A step at the end asks for nothing: a pick from elsewhere does not take the keyboard.
        press(&ui, "Down");
        press(&ui, "Down");
        assert_eq!(picked_id(&rows), Some("id-4".into()));
        steps.clear();
        press(&ui, "Down");
        assert_eq!(steps.take(), [step("id-4", 1)]);
        select(&rows, "id-1");
        settle(&ui);
        press(&ui, "Up");
        assert_eq!(steps.take(), [step("id-4", -1)]);

        // A click takes the keyboard.
        let (ui, rows) = tune(0);
        let steps = answer_steps(&ui, &rows);
        let held = Rc::clone(&rows);
        ui.global::<TuneModel>()
            .on_select_tier(move |id| select(&held, &id));
        click(&row_of(&ui, 2));
        settle(&ui);
        press(&ui, "Down");
        assert_eq!(steps.take(), [step("id-2", 1)]);

        // A row that cannot be picked takes neither the pick nor the keyboard.
        let (ui, rows) = tune(0);
        let picks = Calls::<SharedString>::default();
        ui.global::<TuneModel>().on_select_tier(picks.sink());
        let mut girdle = rows.row_data(2).expect("the third row");
        girdle.selectable = false;
        rows.set_row_data(2, girdle);
        settle(&ui);
        click(&row_of(&ui, 3));
        settle(&ui);
        assert!(!holds_focus(&ui, ROW));
        ui.set_unlocked(false);
        pump(600);
        click(&row_of(&ui, 2));
        settle(&ui);
        assert!(!holds_focus(&ui, ROW));
        assert_eq!(picks.take(), [] as [SharedString; 0]);

        // A picked tier that cannot be tuned is still a Tab stop, and the arrows lead out.
        let (ui, rows) = tune(1);
        let steps = answer_steps(&ui, &rows);
        let mut girdle = rows.row_data(1).expect("the picked row");
        girdle.selectable = false;
        rows.set_row_data(1, girdle);
        settle(&ui);
        tab_to(&ui, ROW);
        press(&ui, "Down");
        assert_eq!(steps.take(), [step("id-2", 1)]);
    });
}

/// Answers a move by taking the picked row out and putting it in one place on, or, with
/// `neighbor`, by doing that with the row after it.
fn answer_moves(
    ui: &TuneTabUnit,
    rows: &Rc<VecModel<TuneTierRow>>,
    neighbor: bool,
) -> Calls<(SharedString, i32)> {
    let moves = Calls::<(SharedString, i32)>::default();
    let sink = moves.sink();
    let rows = Rc::clone(rows);
    ui.global::<TuneModel>().on_move_tier(move |id, direction| {
        sink((id.clone(), direction));
        let Some(at) = place(&rows, &id) else {
            return;
        };
        if neighbor {
            let other = rows.remove(at + 1);
            rows.insert(at, other);
        } else {
            let taken = rows.remove(at);
            rows.insert(at + 1, taken);
        }
    });
    moves
}

#[test]
fn a_moved_tier_keeps_the_keyboard() {
    on_ui_thread(|| {
        // By the keys.
        let (ui, rows) = tune(1);
        let steps = answer_steps(&ui, &rows);
        let _moves = answer_moves(&ui, &rows, false);
        tab_to(&ui, ROW);
        press(&ui, "Alt+Down");
        press(&ui, "Down");
        assert_eq!(steps.take(), [step("id-2", 1)]);

        // By the button that holds the keyboard.
        let (ui, rows) = tune(1);
        let steps = answer_steps(&ui, &rows);
        let moves = answer_moves(&ui, &rows, false);
        tab_to(&ui, ROW);
        press(&ui, "Tab");
        press(&ui, "Tab");
        press(&ui, "Space");
        assert_eq!(moves.take(), [step("id-2", 1)]);
        press(&ui, "Down");
        assert_eq!(steps.take(), [step("id-2", 1)]);

        // By the pointer: the keyboard stays in the angle box.
        let (ui, rows) = tune(1);
        let _moves = answer_moves(&ui, &rows, false);
        click(&find(&ui, AccessibleRole::TextInput, "Tune Angle"));
        click(&find(&ui, AccessibleRole::Button, "Dn"));
        settle(&ui);
        type_text(&ui, "4");
        assert_eq!(shown_angle(&ui), Some("4".into()));

        // A request no row answers ends by itself.
        let (ui, rows) = tune(1);
        let steps = answer_steps(&ui, &rows);
        let _moves = answer_moves(&ui, &rows, true);
        tab_to(&ui, ROW);
        press(&ui, "Alt+Down");
        pump(100);
        assert!(holds_focus(&ui, ROW));
        select(&rows, "id-4");
        settle(&ui);
        press(&ui, "Down");
        assert_eq!(steps.take(), [step("id-2", 1)]);
    });
}
