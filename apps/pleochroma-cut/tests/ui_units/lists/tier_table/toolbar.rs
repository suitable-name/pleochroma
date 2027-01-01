//! What the toolbar above the rows offers: the group's buttons, what a lesson locks, the note
//! of the Simple interface, the filter box and the keys of the list.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, GuideModel, PreferencesModel, TierTableToolbarUnit, click,
    exists, find, keyboard_is_held, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, Model, SharedString, platform::Key};

use super::{click_row, lock_table, press_key, settle, step};
use crate::tier_bench::TierBench;

const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";
const DUPLICATE: &str = "Duplicate this tier, inserted right after it (Ctrl+D).";

/// Answers "Clear" as the app does and counts the presses.
fn answer_clear(bench: &TierBench) -> Calls<()> {
    let cleared = Calls::<()>::default();
    let (weak, sink) = (bench.ui.as_weak(), cleared.sink());
    bench
        .ui
        .global::<EditorModel>()
        .on_clear_multi_select(move || {
            sink(());
            let ui = weak.upgrade().expect("the unit is there");
            let model = ui.global::<EditorModel>();
            let tiers = model.get_tiers();
            for row in 0..tiers.row_count() {
                if let Some(mut item) = tiers.row_data(row) {
                    item.multi_selected = false;
                    tiers.set_row_data(row, item);
                }
            }
            model.set_multi_selected_count(0);
        });
    cleared
}

fn ticked_count(bench: &TierBench) -> i32 {
    bench.ui.global::<EditorModel>().get_multi_selected_count()
}

fn locked_hint(bench: &TierBench) -> SharedString {
    bench.ui.global::<GuideModel>().get_locked_hint()
}

/// Whether the button is on and what it says.
fn button(bench: &TierBench, label: &str) -> (Option<bool>, Option<SharedString>) {
    let element = find(&bench.ui, AccessibleRole::Button, label);
    (
        element.accessible_enabled(),
        element.accessible_description(),
    )
}

fn tick_two(bench: &TierBench) {
    for row in [1, 2] {
        bench.click_with(&step(bench, row), Key::Control);
    }
}

#[test]
fn the_group_delete_button_promises_one_step() {
    on_ui_thread(|| {
        let bench = TierBench::new();
        tick_two(&bench);
        let (_, said) = button(&bench, "Delete");
        assert_eq!(
            said,
            Some("Delete every selected tier, as one Undo step.".into())
        );

        let bench = TierBench::new();
        lock_table(&bench);
        tick_two(&bench);
        assert_eq!(
            button(&bench, "Delete"),
            (Some(false), Some(locked_hint(&bench)))
        );
    });
}

#[test]
fn a_locked_table_can_still_be_ticked_and_cleared() {
    on_ui_thread(|| {
        let bench = TierBench::new();
        let cleared = answer_clear(&bench);
        lock_table(&bench);

        tick_two(&bench);
        press_key(&bench, "Down");
        press_key(&bench, "Space");
        assert_eq!(bench.calls.take(), ["toggle 1", "toggle 2", "toggle 3"]);

        assert_eq!(
            button(&bench, "Clear"),
            (
                Some(true),
                Some("Clear the selection. No tier is changed.".into())
            )
        );
        bench.press(AccessibleRole::Button, "Clear");
        assert_eq!(cleared.take().len(), 1);
        assert_eq!(ticked_count(&bench), 0);

        bench.press(AccessibleRole::Button, "Tier Table Menu");
        assert_eq!(button(&bench, "Select").0, Some(true));
        bench.press(AccessibleRole::Button, "Select");
        bench.press(AccessibleRole::Checkbox, "Add Tier 1 to the selection");
        assert_eq!(bench.calls.take(), ["toggle 0"]);

        // In Select mode a tick box stands where the step number was.
        bench.click_with(&bench.cell(1), Key::Control);
        assert_eq!(ticked_count(&bench), 2);
        for label in ["Delete", "Adopt Sel.", "Offset"] {
            assert_eq!(
                button(&bench, label),
                (Some(false), Some(locked_hint(&bench))),
                "{label}"
            );
        }
        bench.press(AccessibleRole::Button, "Tier Table Menu");
        assert_eq!(
            button(&bench, "Adopt All"),
            (Some(false), Some(locked_hint(&bench)))
        );
        press_key(&bench, "Escape");

        // The row menu: choosing rows stays usable, changing the design does not.
        TierBench::right_click(&bench.cell(0));
        assert_eq!(button(&bench, "Remove from Selection").0, Some(true));
        assert_eq!(button(&bench, DUPLICATE).0, Some(false));
    });
}

#[test]
fn an_open_table_offers_everything() {
    on_ui_thread(|| {
        let bench = TierBench::new();
        tick_two(&bench);
        for label in ["Clear", "Delete", "Adopt Sel.", "Offset"] {
            assert_eq!(button(&bench, label).0, Some(true), "{label}");
        }
        for label in ["Select", "Adopt All"] {
            bench.press(AccessibleRole::Button, "Tier Table Menu");
            assert_eq!(button(&bench, label).0, Some(true), "{label}");
            press_key(&bench, "Escape");
        }
    });
}

#[test]
fn the_note_above_the_tier_table_follows_the_push() {
    on_ui_thread(|| {
        let ui = TierTableToolbarUnit::new().expect("the unit is built");
        for (simple, detached, shown) in [
            (true, true, true),
            (true, false, false),
            (true, true, true),
            (false, true, false),
        ] {
            ui.global::<PreferencesModel>().set_simple_mode(simple);
            ui.global::<EditorModel>().set_any_tier_detached(detached);
            pump(0);
            assert_eq!(exists(&ui, NOTE), shown, "{simple} {detached}");
        }
    });
}

#[test]
fn the_filter_box_takes_the_keyboard_when_it_shows() {
    on_ui_thread(|| {
        for (simple, typed) in [(false, "c1"), (true, "")] {
            let bench = TierBench::new();
            bench
                .ui
                .global::<PreferencesModel>()
                .set_simple_mode(simple);
            pump(0);
            bench.ui.global::<EditorModel>().set_filter_focus_pulse(1);
            settle();
            assert_eq!(keyboard_is_held(&bench.ui), !simple, "simple: {simple}");
            if !simple {
                let filter = find(&bench.ui, AccessibleRole::TextInput, "Filter Tiers");
                assert_eq!(
                    filter.accessible_description().as_deref(),
                    Some(
                        "Type part of a name, an index, a block or a strategy. Tiers that do not match are dimmed."
                    ),
                );
            }
            type_text(&bench.ui, "c1");
            assert_eq!(
                bench
                    .ui
                    .global::<EditorModel>()
                    .get_tier_filter_text()
                    .as_str(),
                typed
            );
        }
    });
}

#[test]
fn backspace_removes_no_tier_and_delete_removes_one() {
    on_ui_thread(|| {
        let bench = TierBench::new();
        click(&bench.cell(1));
        pump(600);
        press_key(&bench, "Backspace");
        press_key(&bench, "Delete");
        assert_eq!(bench.calls.take(), ["remove 1"]);

        // The table scrolls the cursor's row into view.
        let codes: Vec<String> = (1..=40).map(|number| format!("P{number}")).collect();
        let tiers: Vec<(&str, &str, i32)> =
            codes.iter().map(|code| (code.as_str(), "41", 0)).collect();
        let bench = TierBench::of(&tiers);
        bench.ui.set_view_height(700.0);
        pump(0);
        assert!(!exists(&bench.ui, "Step 40"));
        bench.pick(39);
        pump(500);
        let list = find(&bench.ui, AccessibleRole::List, "Tiers");
        let row = step(&bench, 39);
        let top = list.absolute_position().y;
        let bottom = top + list.size().height;
        let y = row.absolute_position().y;
        assert!(y >= top && y + row.size().height <= bottom, "{y}");

        let bench = TierBench::new();
        lock_table(&bench);
        click_row(&bench, 1);
        press_key(&bench, "Delete");
        press_key(&bench, "Ctrl+D");
        assert_eq!(bench.calls.take(), [] as [String; 0]);
    });
}
