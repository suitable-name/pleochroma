//! The keys, the presses and the frames of the picture where Slice and Pick Meet are offered and
//! where they are not, and the crystal axis handle beside them.

use crate::viewport::{Pointer, holding, picture};
use pleochroma_cut_ui_units::{
    Calls, CrystalAxisModel, EditorModel, EditorTierItem, ManipulateModel, SolidPreviewModel,
    SolidViewportUnit, ViewportModel, on_ui_thread, pump,
};
use slint::{
    ComponentHandle as _, ModelRc, SharedString, VecModel,
    platform::{Key, PointerEventButton, WindowEvent},
};

const LEFT: PointerEventButton = PointerEventButton::Left;

/// Clicks the picture once, which gives it the keyboard.
fn take_keyboard(ui: &SolidViewportUnit) {
    let pointer = Pointer { ui };
    pointer.to(500.0, 350.0);
    pointer.down(LEFT);
    pointer.up(LEFT);
    pump(600);
}

/// Presses and releases one key.
fn tap(ui: &SolidViewportUnit, text: SharedString) {
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    pump(0);
}

#[derive(Clone, Copy, Debug)]
enum Press {
    Text(&'static str),
    Special(Key),
    Ctrl(&'static str),
}

fn send(ui: &SolidViewportUnit, press: Press) {
    match press {
        Press::Text(text) => tap(ui, text.into()),
        Press::Special(key) => tap(ui, key.into()),
        Press::Ctrl(text) => holding(ui, Key::Control, || tap(ui, text.into())),
    }
}

/// What is on when a row's keys are pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Off,
    /// A facet of the Slice tool that is not kept.
    Kept,
    Slicing,
    Picking,
}

#[derive(Clone, Copy, Debug)]
struct State {
    tool: Tool,
    pick_available: bool,
    dragging: bool,
    tier: i32,
}

const IDLE: State = State {
    tool: Tool::Off,
    pick_available: true,
    dragging: false,
    tier: -1,
};
const KEPT: State = State {
    tool: Tool::Kept,
    ..IDLE
};
const SLICING: State = State {
    tool: Tool::Slicing,
    ..IDLE
};
const PICKING: State = State {
    tool: Tool::Picking,
    ..IDLE
};

/// What a row's keys did: the calls, then `slice_mode`, `pick_mode` and the selected tier.
type Effect = (&'static [&'static str], bool, bool, i32);

struct KeyRow {
    state: State,
    keys: &'static [Press],
    offered: Effect,
    elsewhere: Effect,
}

const fn row(
    state: State,
    keys: &'static [Press],
    offered: Effect,
    elsewhere: Effect,
) -> KeyRow {
    KeyRow {
        state,
        keys,
        offered,
        elsewhere,
    }
}

/// The log of every callback a key of a tool can reach.
fn watch(ui: &SolidViewportUnit) -> Calls<&'static str> {
    let log = Calls::<&'static str>::default();
    let model = ui.global::<ManipulateModel>();
    let sink = log.sink();
    model.on_slice_keep(move || sink("keep"));
    let sink = log.sink();
    model.on_slice_flip(move || sink("flip"));
    let sink = log.sink();
    model.on_slice_discard(move || sink("discard"));
    let sink = log.sink();
    model.on_slice_toggled(move || sink("slice toggled"));
    let sink = log.sink();
    model.on_pick_toggled(move || sink("pick toggled"));
    let sink = log.sink();
    model.on_pick_accept(move || sink("accept"));
    let sink = log.sink();
    model.on_pick_step(move |step| sink(if step > 0 { "step 1" } else { "step -1" }));
    log
}

fn run_row(number: usize, mode: i32, key_row: &KeyRow) {
    let ui = picture(mode);
    take_keyboard(&ui);
    let model = ui.global::<ManipulateModel>();
    let editor = ui.global::<EditorModel>();
    let state = key_row.state;
    let tiers = vec![EditorTierItem::default(); 3];
    editor.set_tiers(ModelRc::new(VecModel::from(tiers)));
    editor.set_selected_tier_index(state.tier);
    model.set_provisional_active(state.tool == Tool::Kept);
    model.set_slice_mode(state.tool == Tool::Slicing);
    model.set_pick_mode(state.tool == Tool::Picking);
    model.set_pick_available(state.pick_available);
    model.set_dragging(state.dragging);
    pump(0);
    let log = watch(&ui);
    for &press in key_row.keys {
        send(&ui, press);
    }
    let wanted = if matches!(mode, 0 | 2 | 5) {
        key_row.offered
    } else {
        key_row.elsewhere
    };
    let got = (
        log.take(),
        model.get_slice_mode(),
        model.get_pick_mode(),
        editor.get_selected_tier_index(),
    );
    assert_eq!(
        got,
        (wanted.0.to_vec(), wanted.1, wanted.2, wanted.3),
        "row {number}, mode {mode}"
    );
}

#[test]
fn the_keys_of_a_tool_work_only_where_the_picture_offers_it() {
    use Press::{Ctrl, Special, Text};
    const RETURN: &[Press] = &[Special(Key::Return)];
    const ESCAPE: &[Press] = &[Special(Key::Escape)];
    const NONE: Effect = (&[], false, false, -1);
    const HELD: State = State { tier: 1, ..KEPT };
    on_ui_thread(|| {
        let rows = [
            row(KEPT, RETURN, (&["keep"], false, false, -1), NONE),
            row(KEPT, &[Text("f")], (&["flip"], false, false, -1), NONE),
            row(KEPT, &[Ctrl("f")], NONE, NONE),
            row(KEPT, ESCAPE, (&["discard"], false, false, -1), NONE),
            row(
                SLICING,
                ESCAPE,
                (&["slice toggled"], false, false, -1),
                (&[], true, false, -1),
            ),
            row(
                PICKING,
                ESCAPE,
                (&["pick toggled"], false, false, -1),
                (&[], false, true, -1),
            ),
            row(
                PICKING,
                RETURN,
                (&["accept"], false, true, -1),
                (&[], false, true, -1),
            ),
            row(
                PICKING,
                &[Special(Key::RightArrow), Special(Key::DownArrow)],
                (&["step 1", "step 1"], false, true, -1),
                (&[], false, true, 0),
            ),
            row(
                PICKING,
                &[Special(Key::LeftArrow), Special(Key::UpArrow)],
                (&["step -1", "step -1"], false, true, -1),
                (&[], false, true, 2),
            ),
            row(IDLE, &[Text("s")], (&["slice toggled"], true, false, -1), NONE),
            row(IDLE, &[Text("m")], (&["pick toggled"], false, true, -1), NONE),
            row(
                State {
                    pick_available: false,
                    ..IDLE
                },
                &[Text("m")],
                NONE,
                NONE,
            ),
            row(
                State {
                    dragging: true,
                    ..IDLE
                },
                &[Text("s")],
                NONE,
                NONE,
            ),
            row(
                HELD,
                &[
                    Special(Key::DownArrow),
                    Special(Key::UpArrow),
                    Special(Key::PageDown),
                    Special(Key::PageUp),
                ],
                (&[], false, false, 1),
                (&[], false, false, 1),
            ),
            row(
                HELD,
                ESCAPE,
                (&["discard"], false, false, 1),
                (&[], false, false, 1),
            ),
            row(State { tier: 1, ..IDLE }, ESCAPE, NONE, NONE),
        ];
        for (index, key_row) in rows.iter().enumerate() {
            for mode in 0..6 {
                run_row(index + 1, mode, key_row);
            }
        }
    });
}

#[test]
fn a_gesture_ends_with_its_tool() {
    on_ui_thread(|| {
        let ui = picture(0);
        let model = ui.global::<ManipulateModel>();
        model.set_slice_mode(true);
        pump(0);
        let cancelled = Calls::<()>::default();
        let went_on = Calls::<&'static str>::default();
        let sink = cancelled.sink();
        model.on_slice_cancel(move || sink(()));
        let sink = went_on.sink();
        model.on_slice_end(move |_, _| sink("end"));
        let sink = went_on.sink();
        model.on_slice_move(move |_, _| sink("move"));
        let pointer = Pointer { ui: &ui };
        pointer.to(500.0, 350.0);
        pointer.down(LEFT);
        ui.global::<SolidPreviewModel>().set_view_mode(2);
        pump(0);
        assert_eq!(cancelled.take().len(), 0, "both pictures have the tool");
        ui.global::<SolidPreviewModel>().set_view_mode(1);
        pump(0);
        assert_eq!(cancelled.take().len(), 1);
        went_on.clear();
        pointer.to(520.0, 350.0);
        pointer.up(LEFT);
        assert_eq!(went_on.take(), [] as [&str; 0]);
    });
}

/// Lets the crystal axis be drawn and hit.
fn show_axis(ui: &SolidViewportUnit) {
    let axis = ui.global::<CrystalAxisModel>();
    axis.set_overlay_visible(true);
    axis.on_hit_test(|_, _| 0);
    pump(0);
}

#[test]
fn an_axis_handle_can_be_grabbed_in_the_diagram_while_slice_waits() {
    on_ui_thread(|| {
        for (mode, grabbed, sliced) in [(3, 1, 0), (0, 0, 1)] {
            let ui = picture(mode);
            show_axis(&ui);
            let model = ui.global::<ManipulateModel>();
            model.set_slice_mode(true);
            pump(0);
            let drags = Calls::<()>::default();
            let lines = Calls::<()>::default();
            let sink = drags.sink();
            ui.global::<CrystalAxisModel>()
                .on_drag_begin(move |_, _, _| sink(()));
            let sink = lines.sink();
            model.on_slice_begin(move |_, _| sink(()));
            let pointer = Pointer { ui: &ui };
            pointer.to(500.0, 350.0);
            pointer.down(LEFT);
            pointer.up(LEFT);
            assert_eq!(drags.take().len(), grabbed, "mode {mode}: the axis");
            assert_eq!(lines.take().len(), sliced, "mode {mode}: the line");
        }
    });
}

#[test]
fn a_tool_that_owns_the_pointer_leaves_the_axis_handle_dark() {
    on_ui_thread(|| {
        // View mode, Slice, Pick Meet, axis shown, view owner, hover and press reach the axis.
        let rows = [
            (0, false, false, true, 1, true),
            (0, true, false, true, 1, false),
            (0, false, true, true, 1, false),
            (3, true, false, true, 1, true),
            (0, false, false, false, 1, false),
            (0, false, false, true, 2, false),
        ];
        for (mode, slice, pick, shown, owner, reaches) in rows {
            let ui = picture(mode);
            if shown {
                show_axis(&ui);
            }
            ui.global::<ViewportModel>().set_view_owner(owner);
            ui.global::<ManipulateModel>().set_slice_mode(slice);
            ui.global::<ManipulateModel>().set_pick_mode(pick);
            pump(0);
            let hovers = Calls::<(f32, f32)>::default();
            let drags = Calls::<()>::default();
            let axis = ui.global::<CrystalAxisModel>();
            let sink = hovers.sink();
            axis.on_hover(move |x, y| sink((x, y)));
            let sink = drags.sink();
            axis.on_drag_begin(move |_, _, _| sink(()));
            let pointer = Pointer { ui: &ui };
            pointer.to(500.0, 350.0);
            pointer.down(LEFT);
            pointer.up(LEFT);
            let row = format!("mode {mode}, slice {slice}, pick {pick}, {shown}, owner {owner}");
            // Slint sends one more move at the same place after a release.
            let mut at = hovers.take();
            at.dedup();
            let wanted: &[(f32, f32)] = if reaches { &[(500.0, 350.0)] } else { &[] };
            assert_eq!(at, wanted, "{row}");
            assert_eq!(drags.take().len(), usize::from(reaches), "{row}");
        }
    });
}

#[test]
fn a_tool_that_is_switched_on_puts_the_lit_handle_out() {
    on_ui_thread(|| {
        let ui = picture(0);
        show_axis(&ui);
        let axis = ui.global::<CrystalAxisModel>();
        let hovers = Calls::<(f32, f32)>::default();
        let sink = hovers.sink();
        axis.on_hover(move |x, y| sink((x, y)));
        let weak = ui.as_weak();
        axis.on_drag_begin(move |_, _, _| {
            if let Some(ui) = weak.upgrade() {
                ui.global::<CrystalAxisModel>().set_dragging(true);
            }
        });
        let pointer = Pointer { ui: &ui };
        pointer.to(500.0, 350.0);
        hovers.clear();
        let model = ui.global::<ManipulateModel>();
        model.set_slice_mode(true);
        pump(0);
        assert_eq!(hovers.take(), [(-1.0, -1.0)]);
        model.set_slice_mode(false);
        pump(0);
        assert_eq!(hovers.take(), [] as [(f32, f32); 0]);

        pointer.down(LEFT);
        hovers.clear();
        model.set_slice_mode(true);
        pump(0);
        assert!(hovers.take().is_empty(), "under a running axis drag");
    });
}

#[test]
fn a_new_frame_leaves_the_readout_empty_during_pick_meet() {
    on_ui_thread(|| {
        // The row, view mode, Pick Meet, button held, pointer inside, view owner, calls of the
        // Solid hover and of the Diagram hover.
        let rows = [
            ('a', 0, false, false, true, 1, 1, 0),
            ('b', 0, true, false, true, 1, 0, 0),
            ('c', 3, true, false, true, 1, 0, 1),
            ('d', 0, false, true, true, 1, 0, 0),
            ('e', 0, false, false, false, 1, 0, 0),
            ('f', 0, false, false, true, 2, 0, 0),
        ];
        for (row, mode, pick, held, inside, owner, solid_calls, diagram_calls) in rows {
            let ui = picture(mode);
            ui.global::<ViewportModel>().set_view_owner(owner);
            ui.global::<ManipulateModel>().set_pick_mode(pick);
            pump(0);
            let pointer = Pointer { ui: &ui };
            if inside {
                pointer.to(500.0, 350.0);
            }
            if held {
                pointer.down(LEFT);
            }
            let preview = ui.global::<SolidPreviewModel>();
            let solid = Calls::<(f32, f32)>::default();
            let diagram = Calls::<(f32, f32)>::default();
            let sink = solid.sink();
            preview.on_facet_hover(move |x, y| sink((x, y)));
            let sink = diagram.sink();
            preview.on_diagram_facet_hover(move |x, y| sink((x, y)));
            preview.set_hover_text("P1".into());
            preview.set_frame_serial(1);
            pump(0);
            assert_eq!(solid.take().len(), solid_calls, "row {row}");
            assert_eq!(diagram.take().len(), diagram_calls, "row {row}");
            if !inside {
                assert_eq!(preview.get_hover_text(), "", "row {row}");
            }
        }
    });
}
