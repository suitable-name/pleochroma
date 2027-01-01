//! The rows of the tier table: every part of a row answers a press and a click alike, and an F2
//! request names a tier and is answered once.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, EditorTierItem, ElementHandle, GuideModel, GuideStepData,
    RelationModel, TierCellEdit, TierTableEntry, TierTableModel, TierTableRowKind, click, exists,
    find, focus_path, keys, on_ui_thread, pump, wheel,
};
use slint::{
    ComponentHandle, Model, ModelRc, SharedString, VecModel,
    platform::{Key, WindowEvent},
};

use crate::tier_bench::TierBench;

mod toolbar;

/// Settles the pending changes and lets the timers and animations run.
fn settle() {
    pump(0);
    pump(50);
}

/// The step number of a row, which is beside the angle.
fn step(bench: &TierBench, row: usize) -> ElementHandle {
    find(
        &bench.ui,
        AccessibleRole::Text,
        &format!("Step {}", row + 1),
    )
}

/// A click beside the angle, with the pause that keeps the next one from being a double click.
fn click_row(bench: &TierBench, row: usize) {
    click(&step(bench, row));
    pump(600);
}

fn identity(bench: &TierBench) -> String {
    bench.ui.global::<TierCellEdit>().get_identity().to_string()
}

fn angle_text(bench: &TierBench) -> String {
    bench.ui.global::<TierCellEdit>().get_text().to_string()
}

fn selected(bench: &TierBench) -> i32 {
    bench.ui.global::<EditorModel>().get_selected_tier_index()
}

fn press_key(bench: &TierBench, chord: &str) {
    keys(&bench.ui, chord);
    settle();
}

/// Sends keys one after the other, with no pass of the event loop between them.
fn send_unpumped(bench: &TierBench, list: &[Key]) {
    for &key in list {
        let text = SharedString::from(key);
        let window = bench.ui.window();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
    }
}

fn set_tier(bench: &TierBench, row: usize, change: impl FnOnce(&mut EditorTierItem)) {
    let tiers = bench.ui.global::<EditorModel>().get_tiers();
    let mut item = tiers.row_data(row).expect("the row");
    change(&mut item);
    tiers.set_row_data(row, item);
    pump(0);
}

/// Opens a guide whose step leaves the tier table locked.
fn lock_table(bench: &TierBench) {
    let guide = bench.ui.global::<GuideModel>();
    guide.set_steps(ModelRc::new(VecModel::from(vec![GuideStepData::default()])));
    guide.set_open(true);
    pump(0);
}

fn count_driven(bench: &TierBench) -> Calls<()> {
    let told = Calls::<()>::default();
    let sink = told.sink();
    bench
        .ui
        .global::<RelationModel>()
        .on_explain_driven_angle(move || sink(()));
    told
}

/// Presses Tab until the tier list holds the keyboard.
fn tab_into_list(bench: &TierBench) {
    for _ in 0..40 {
        press_key(bench, "Tab");
        if focus_path(&bench.ui)
            .iter()
            .any(|name| name.ends_with("table-focus"))
        {
            return;
        }
    }
    panic!("Tab never reached the tier list");
}

fn click_filter(bench: &TierBench) {
    click(&find(&bench.ui, AccessibleRole::TextInput, "Filter Tiers"));
    pump(600);
}

/// The state mark says the sentence and shows the look Rust hands over, whatever else the row
/// holds.
#[test]
fn the_mark_of_a_tier_reads_the_sentence_of_its_state() {
    const ESTIMATE: &str =
        "No meet point was found, so the depth is an estimate. Check what this tier meets.";
    on_ui_thread(|| {
        let bench = TierBench::new();
        set_tier(&bench, 2, |item| {
            item.state_text = ESTIMATE.into();
            item.needs_look = true;
            item.strategy_is_uncertain = false;
        });
        set_tier(&bench, 3, |item| {
            item.state_text = "Solved".into();
            item.needs_look = false;
            item.strategy_is_uncertain = true;
        });
        assert!(exists(&bench.ui, ESTIMATE));
        assert!(exists(&bench.ui, "Solved"));
        assert!(!exists(&bench.ui, "Not solved yet"));
    });
}

#[test]
fn the_angle_column_is_part_of_the_row() {
    on_ui_thread(|| {
        for angle in [true, false] {
            let target = |bench: &TierBench, row: usize| {
                if angle {
                    bench.cell(row)
                } else {
                    step(bench, row)
                }
            };

            // (a) A right-click opens the menu of the row.
            let bench = TierBench::new();
            TierBench::right_click(&target(&bench, 4));
            assert!(exists(&bench.ui, "Tier Actions"), "angle: {angle}");
            let menu = bench.ui.global::<EditorModel>().get_row_menu_item();
            assert_eq!(menu.index, 4, "angle: {angle}");

            // (b) Ctrl and Cmd tick the row and leave the selection.
            for held in [Key::Control, Key::Meta] {
                let bench = TierBench::new();
                bench.pick(1);
                bench.click_with(&target(&bench, 4), held);
                assert_eq!(bench.calls.take(), ["toggle 4"], "angle: {angle}");
                assert_eq!(selected(&bench), 1, "angle: {angle}");
            }

            // (c) Shift ticks the range.
            let bench = TierBench::new();
            bench.pick(1);
            bench.click_with(&target(&bench, 3), Key::Shift);
            assert_eq!(bench.calls.take(), ["range 3"], "angle: {angle}");

            // (d) A plain click selects and gives the list the keyboard.
            let bench = TierBench::new();
            click(&target(&bench, 1));
            pump(600);
            assert_eq!(selected(&bench), 1, "angle: {angle}");
            press_key(&bench, "F2");
            assert_eq!(identity(&bench), "id-G1", "angle: {angle}");
            assert_eq!(angle_text(&bench), "90", "angle: {angle}");
            press_key(&bench, "Escape");
            assert_eq!(identity(&bench), "", "angle: {angle}");
            press_key(&bench, "Down");
            assert_eq!(selected(&bench), 2, "angle: {angle}");
            press_key(&bench, "Home");
            assert_eq!(selected(&bench), 0, "angle: {angle}");
            press_key(&bench, "End");
            let tiers = bench.ui.global::<EditorModel>().get_tiers().row_count();
            assert_eq!(
                selected(&bench),
                i32::try_from(tiers).expect("tier count fits") - 1
            );
        }
    });
}

/// Two clicks on the angle close enough to be a double click.
fn double_click(cell: &ElementHandle) {
    click(cell);
    click(cell);
    pump(600);
}

#[test]
fn a_double_click_opens_the_angle_and_two_ctrl_clicks_do_not() {
    on_ui_thread(|| {
        // 1: plain.
        let bench = TierBench::new();
        double_click(&bench.cell(2));
        assert_eq!(identity(&bench), "id-C1");

        // 2: with Ctrl held over both clicks.
        let bench = TierBench::new();
        let cell = bench.cell(2);
        let held = SharedString::from(Key::Control);
        bench
            .ui
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: held.clone() });
        click(&cell);
        click(&cell);
        bench
            .ui
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text: held });
        pump(600);
        assert_eq!(identity(&bench), "");
        assert_eq!(bench.calls.take(), ["toggle 2", "toggle 2"]);

        // 3: a driven angle says why.
        let bench = TierBench::new();
        let cell = bench.cell(2);
        set_tier(&bench, 2, |item| item.relation_text = "P1 - 2".into());
        let told = count_driven(&bench);
        double_click(&cell);
        assert_eq!(identity(&bench), "");
        assert_eq!(told.take().len(), 1);

        // 4: a locked table.
        let bench = TierBench::new();
        lock_table(&bench);
        double_click(&bench.cell(2));
        assert_eq!(identity(&bench), "");

        // 5: a concave tier is selected, never ticked.
        let bench = TierBench::of(&[("P1", "41", 0), ("G1", "90", 0), ("F1", "35", 1)]);
        double_click(&bench.cell(2));
        assert_eq!(identity(&bench), "");
        bench.click_with(&bench.cell(2), Key::Control);
        assert_eq!(selected(&bench), 2);
        assert_eq!(bench.calls.take(), [] as [String; 0]);
    });
}

/// A right-click and, after the menu is closed, a click on one part of the row.
fn right_then_left(bench: &TierBench, part: &ElementHandle, row: i32) {
    TierBench::right_click(part);
    assert!(exists(&bench.ui, "Tier Actions"), "row {row}");
    let menu = bench.ui.global::<EditorModel>().get_row_menu_item();
    assert_eq!(menu.index, row);
    assert!(bench.calls.take().is_empty(), "row {row}");
    press_key(bench, "Escape");
    click(part);
    pump(600);
}

/// A bench that records what the code button asks for.
fn part_bench() -> (TierBench, Calls<(i32, String)>) {
    let bench = TierBench::new();
    let angles = Calls::<(i32, String)>::default();
    let sink = angles.sink();
    bench
        .ui
        .global::<EditorModel>()
        .on_inline_set_angle(move |row, text| sink((row, text.to_string())));
    (bench, angles)
}

#[test]
fn every_part_of_the_row_opens_the_menu() {
    on_ui_thread(|| {
        // 1: the "..." button.
        let (bench, angles) = part_bench();
        let part = find(&bench.ui, AccessibleRole::Button, "Actions for Tier 3");
        right_then_left(&bench, &part, 2);
        assert!(exists(&bench.ui, "Tier Actions"));
        assert_eq!(angles.take(), [] as [(i32, String); 0]);

        // 2: the code of a tier at 0 degrees.
        let (bench, angles) = part_bench();
        set_tier(&bench, 4, |item| item.block = "Crown".into());
        let part = find(&bench.ui, AccessibleRole::Button, "T");
        TierBench::right_click(&part);
        assert!(exists(&bench.ui, "Tier Actions"));
        assert_eq!(
            bench.ui.global::<EditorModel>().get_row_menu_item().index,
            4
        );
        assert_eq!(angles.take(), [] as [(i32, String); 0]);
        press_key(&bench, "Escape");
        click(&part);
        pump(600);
        assert_eq!(angles.take(), [(4, "-0".to_owned())]);

        // 3: the tick column in Select mode.
        let (bench, angles) = part_bench();
        bench.press(AccessibleRole::Button, "Tier Table Menu");
        bench.press(AccessibleRole::Button, "Select");
        let part = find(
            &bench.ui,
            AccessibleRole::Checkbox,
            "Add Tier 3 to the selection",
        );
        right_then_left(&bench, &part, 2);
        assert_eq!(bench.calls.take(), ["toggle 2"]);
        assert_eq!(angles.take(), [] as [(i32, String); 0]);

        // 4: the step number.
        let (bench, angles) = part_bench();
        let part = step(&bench, 2);
        right_then_left(&bench, &part, 2);
        assert_eq!(selected(&bench), 2);
        assert_eq!(angles.take(), [] as [(i32, String); 0]);
    });
}

/// Opens the menu of `row` with a right click on its angle or with its "..." button. The step
/// number is no target here: the tick of a ticked row takes its place.
fn open_tier_menu(bench: &TierBench, row: usize, by_button: bool) {
    if by_button {
        bench.press(
            AccessibleRole::Button,
            &format!("Actions for Tier {}", row + 1),
        );
    } else {
        TierBench::right_click(&bench.cell(row));
    }
    assert!(exists(&bench.ui, "Tier Actions"), "row {row}");
}

#[test]
fn opening_a_menu_changes_no_selection_and_no_group() {
    on_ui_thread(|| {
        let cases = [
            (
                1,
                "Take this tier out of the ticked group.",
                "tick 1 false",
                "id-G1",
            ),
            (
                4,
                "Tick this tier for a batch change, as Ctrl+click or Space does.",
                "tick 4 true",
                "id-T",
            ),
        ];
        for by_button in [false, true] {
            for (row, hint, call, id) in cases {
                let bench = TierBench::new();
                bench.pick(0);
                bench.click_with(&step(&bench, 1), Key::Control);
                bench.click_with(&step(&bench, 2), Key::Control);
                drop(bench.calls.take());
                let label = if row == 1 {
                    "Remove from Selection"
                } else {
                    "Add to Selection"
                };

                open_tier_menu(&bench, row, by_button);
                assert_eq!(selected(&bench), 0, "row {row}");
                assert!(bench.calls.take().is_empty(), "row {row}");
                let item = find(&bench.ui, AccessibleRole::Button, label);
                assert_eq!(item.accessible_description().as_deref(), Some(hint));
                click(&item);
                pump(600);
                assert_eq!(bench.calls.take(), [call]);

                open_tier_menu(&bench, row, by_button);
                press_key(&bench, "Escape");
                press_key(&bench, "F2");
                assert_eq!(identity(&bench), id, "row {row}");
                assert_eq!(selected(&bench), 0, "row {row}");
            }
        }

        let bench = TierBench::of(&[("P1", "41", 0), ("F1", "35", 1)]);
        TierBench::right_click(&step(&bench, 1));
        assert!(exists(&bench.ui, "Tier Actions"));
        assert!(!exists(&bench.ui, "Add to Selection"));
    });
}

#[test]
fn a_ctrl_click_keeps_the_cursor_on_its_row() {
    on_ui_thread(|| {
        // 1: the list gains the keyboard by the Ctrl click.
        let bench = TierBench::new();
        bench.pick(1);
        click_filter(&bench);
        bench.click_with(&bench.cell(4), Key::Control);
        press_key(&bench, "F2");
        assert_eq!(identity(&bench), "id-T");
        assert_eq!(angle_text(&bench), "0");

        // 2: nothing selected, so no cursor and nothing to edit.
        let bench = TierBench::new();
        tab_into_list(&bench);
        press_key(&bench, "F2");
        assert_eq!(identity(&bench), "");
        assert_eq!(bench.calls.take(), [] as [String; 0]);

        // 3: the last row goes while the list is left.
        let bench = TierBench::new();
        bench.pick(4);
        click_filter(&bench);
        let tiers = bench.ui.global::<EditorModel>().get_tiers();
        tiers
            .as_any()
            .downcast_ref::<VecModel<EditorTierItem>>()
            .expect("the bench's model")
            .remove(4);
        pump(0);
        tab_into_list(&bench);
        press_key(&bench, "Up");
        assert_eq!(selected(&bench), 2);
    });
}

#[test]
fn f2_works_again_after_the_tiers_tab_was_left() {
    on_ui_thread(|| {
        let bench = TierBench::new();
        click_row(&bench, 1);
        press_key(&bench, "F2");
        assert_eq!(identity(&bench), "id-G1");
        assert_eq!(angle_text(&bench), "90");
        press_key(&bench, "Escape");

        bench.ui.set_shown(false);
        pump(0);
        bench.ui.set_shown(true);
        settle();
        assert_eq!(identity(&bench), "");
        assert_eq!(bench.ui.global::<TierCellEdit>().get_requested(), "");

        click_row(&bench, 1);
        press_key(&bench, "F2");
        assert_eq!(identity(&bench), "id-G1");
        assert_eq!(angle_text(&bench), "90");
    });
}

/// A tier picked while the view was away is scrolled into view when the view comes back.
#[test]
fn a_tier_picked_while_the_view_was_away_is_shown() {
    on_ui_thread(|| {
        let bench = far_cursor();
        bench.ui.set_shown(false);
        pump(0);
        bench.pick(39);
        bench.ui.set_shown(true);
        settle();
        pump(500);
        assert!(
            exists(&bench.ui, "Step 40"),
            "the picked row is out of view"
        );
    });
}

/// Puts a flat tier "C2" before the concave one, which is the third row.
fn insert_flat_third(bench: &TierBench) {
    let model = bench.ui.global::<EditorModel>();
    let identities = model.get_tier_form_identities();
    identities
        .as_any()
        .downcast_ref::<VecModel<SharedString>>()
        .expect("the bench's model")
        .insert(2, "id-C2".into());
    let tiers = model.get_tiers();
    let tiers = tiers
        .as_any()
        .downcast_ref::<VecModel<EditorTierItem>>()
        .expect("the bench's model");
    let mut copy = tiers.row_data(1).expect("the row");
    copy.index = 2;
    copy.table_row = 2;
    copy.code = "C2".into();
    tiers.insert(2, copy);
    let mut concave = tiers.row_data(3).expect("the row");
    concave.index = 3;
    concave.table_row = 3;
    tiers.set_row_data(3, concave);
    let table = model.get_table_rows();
    let table = table
        .as_any()
        .downcast_ref::<VecModel<TierTableEntry>>()
        .expect("the bench's model");
    table.insert(
        2,
        TierTableEntry {
            kind: TierTableRowKind::Tier,
            tier: 2,
            ..TierTableEntry::default()
        },
    );
    let mut behind = table.row_data(3).expect("the entry");
    behind.tier = 3;
    table.set_row_data(3, behind);
    settle();
}

#[test]
fn an_f2_on_a_concave_tier_says_why_and_leaves_nothing_behind() {
    on_ui_thread(|| {
        let bench = TierBench::of(&[("P1", "41", 0), ("C1", "35", 0), ("CP", "20", 1)]);
        let told = Calls::<()>::default();
        let sink = told.sink();
        bench
            .ui
            .global::<TierTableModel>()
            .on_explain_concave_angle(move || sink(()));
        assert_eq!(
            bench.cell(2).accessible_description().as_deref(),
            Some("Concave tier. Its angle is set in its form, in the Tier tab of the inspector.")
        );

        click_row(&bench, 0);
        press_key(&bench, "Down");
        press_key(&bench, "Down");
        press_key(&bench, "F2");
        assert_eq!(told.take().len(), 1);
        assert_eq!(identity(&bench), "");

        insert_flat_third(&bench);
        build_rows(&bench, "Step 4");
        assert_eq!(identity(&bench), "");
    });
}

/// Forty tiers in a short window, the cursor on the last one and its row scrolled out of view.
fn far_cursor() -> TierBench {
    let codes: Vec<String> = (1..=40).map(|number| format!("P{number}")).collect();
    let tiers: Vec<(&str, &str, i32)> = codes.iter().map(|code| (code.as_str(), "41", 0)).collect();
    let bench = TierBench::of(&tiers);
    bench.ui.set_view_height(700.0);
    pump(0);
    click_row(&bench, 0);
    press_key(&bench, "End");
    pump(500);
    wheel(&step(&bench, 39), 20_000.0);
    pump(500);
    // The query walks the tree, so the list drops the row that left the view.
    assert!(!exists(&bench.ui, "Step 40"));
    bench
}

/// Makes the list build the rows now in view, so that a new cell runs its `init`.
fn build_rows(bench: &TierBench, shown: &str) {
    assert!(exists(&bench.ui, shown), "{shown}");
    settle();
}

#[test]
fn a_request_is_answered_by_its_tier_or_dropped() {
    on_ui_thread(|| {
        // 1: a row made later answers.
        let bench = far_cursor();
        press_key(&bench, "F2");
        build_rows(&bench, "Step 40");
        assert_eq!(identity(&bench), "id-P40");

        // 2: a driven angle says why.
        let bench = TierBench::new();
        set_tier(&bench, 1, |item| item.relation_text = "P1 - 2".into());
        let told = count_driven(&bench);
        click_row(&bench, 1);
        press_key(&bench, "F2");
        assert_eq!(identity(&bench), "");
        assert_eq!(told.take().len(), 1);

        // 3: a locked table.
        let bench = TierBench::new();
        lock_table(&bench);
        click_row(&bench, 0);
        press_key(&bench, "F2");
        assert_eq!(identity(&bench), "");
        assert_eq!(
            bench.cell(0).accessible_description(),
            Some(bench.ui.global::<GuideModel>().get_locked_hint())
        );

        // 4: no tiers.
        let bench = TierBench::of(&[]);
        press_key(&bench, "Tab");
        press_key(&bench, "F2");
        assert_eq!(identity(&bench), "");

        // 5: the cursor moves on while a request waits for its row. F2 itself builds the row
        // it scrolls to in the same event, so the waiting request is put here.
        let bench = far_cursor();
        let edit = bench.ui.global::<TierCellEdit>();
        edit.set_requested("id-P40".into());
        press_key(&bench, "Up");
        assert_eq!(selected(&bench), 38);
        assert_eq!(edit.get_requested(), "");
        press_key(&bench, "Down");
        build_rows(&bench, "Step 40");
        assert_eq!(identity(&bench), "");

        // 6: the late move keeps a request for the tier it moved to.
        let bench = TierBench::new();
        click_row(&bench, 0);
        send_unpumped(&bench, &[Key::DownArrow, Key::F2]);
        settle();
        assert_eq!(identity(&bench), "id-G1");
    });
}
