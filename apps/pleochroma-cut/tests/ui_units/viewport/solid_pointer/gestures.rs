//! The drags of the picture: how each one starts and ends, which buttons and keys pick it, and
//! who gets each motion of the pointer.

use crate::viewport::{Pointer, holding, picture};
use pleochroma_cut_ui_units::{
    Calls, CrystalAxisModel, ManipulateModel, OpticalModel, SolidPreviewModel, SolidViewportUnit,
    ViewportModel, exists, find_id, on_ui_thread, pump,
};
use slint::{
    ComponentHandle as _,
    platform::{Key, PointerEventButton},
};

const LEFT: PointerEventButton = PointerEventButton::Left;
const MIDDLE: PointerEventButton = PointerEventButton::Middle;
const RIGHT: PointerEventButton = PointerEventButton::Right;

const STALE_NOTE: &str = "Render is behind the current edit -- edges hidden until it catches up";

/// Lets `handle_hit_test` find a facet handle and `drag_begin` grant the drag.
fn grab_handles(ui: &SolidViewportUnit) {
    let manipulate = ui.global::<ManipulateModel>();
    manipulate.set_handles_visible(true);
    manipulate.on_handle_hit_test(|_, _| 0);
    let weak = ui.as_weak();
    manipulate.on_drag_begin(move |_, _, _| {
        if let Some(ui) = weak.upgrade() {
            ui.global::<ManipulateModel>().set_dragging(true);
        }
    });
    pump(0);
}

/// Lets the crystal axis be drawn, hit and dragged.
fn grab_axis(ui: &SolidViewportUnit) {
    let axis = ui.global::<CrystalAxisModel>();
    axis.set_overlay_visible(true);
    axis.on_hit_test(|_, _| 0);
    let weak = ui.as_weak();
    axis.on_drag_begin(move |_, _, _| {
        if let Some(ui) = weak.upgrade() {
            ui.global::<CrystalAxisModel>().set_dragging(true);
        }
    });
    pump(0);
}

#[test]
fn a_middle_press_alone_is_no_drag() {
    on_ui_thread(|| {
        let ui = picture(2);
        ui.global::<ViewportModel>().set_has_render(true);
        ui.global::<SolidPreviewModel>()
            .set_trace_matches_solid(false);
        pump(0);
        let note = || exists(&ui, STALE_NOTE);
        let pointer = Pointer { ui: &ui };
        pointer.to(500.0, 350.0);
        pointer.down(LEFT);
        pointer.to(520.0, 350.0);
        pointer.up(LEFT);
        assert!(note(), "after the orbit");

        for (button, from) in [(MIDDLE, 520.0), (LEFT, 523.0)] {
            pointer.to(from, 350.0);
            pointer.down(button);
            assert!(note(), "{button:?}: the press alone");
            pointer.to(from + 2.0, 350.0);
            assert!(note(), "{button:?}: 2 px");
            pointer.to(from + 3.0, 350.0);
            assert!(!note(), "{button:?}: 3 px");
            pointer.up(button);
            assert!(note(), "{button:?}: released");
        }
    });
}

#[derive(Clone, Copy, Debug)]
enum Act {
    Down(PointerEventButton),
    Up(PointerEventButton),
    Leave,
    /// The material editor opens, which switches the picture's pointer area off.
    CloseArea,
    To(f32),
}

/// One case of the begin and end calls of a drag.
struct Gesture {
    mode: i32,
    held: &'static [Key],
    acts: &'static [Act],
    log: &'static [&'static str],
}

/// Runs `body` while every key of `keys` is held down.
fn with_keys(ui: &SolidViewportUnit, keys: &[Key], body: &dyn Fn()) {
    match keys.split_first() {
        Some((key, rest)) => holding(ui, *key, || with_keys(ui, rest, body)),
        None => body(),
    }
}

fn run_gesture(row: usize, gesture: &Gesture) {
    let ui = picture(gesture.mode);
    let viewport = ui.global::<ViewportModel>();
    let log = Calls::<&'static str>::default();
    let sink = log.sink();
    viewport.on_camera_drag_begin(move || sink("begin"));
    let sink = log.sink();
    viewport.on_camera_drag_end(move || sink("end"));
    let sink = log.sink();
    viewport.on_stone_pose_drag_begin(move || sink("pose begin"));
    let sink = log.sink();
    viewport.on_stone_pose_drag_end(move || sink("pose end"));
    let pointer = Pointer { ui: &ui };
    pointer.to(500.0, 350.0);
    with_keys(&ui, gesture.held, &|| {
        for act in gesture.acts {
            match *act {
                Act::Down(button) => pointer.down(button),
                Act::Up(button) => pointer.up(button),
                Act::Leave => pointer.leave(),
                Act::CloseArea => {
                    ui.global::<ViewportModel>().set_material_editor_open(true);
                    pump(0);
                }
                Act::To(x) => pointer.to(x, 350.0),
            }
        }
    });
    assert_eq!(log.take(), gesture.log, "row {row}");
}

const ONE: &[&str] = &["begin", "end"];
const TWO: &[&str] = &["begin", "end", "begin", "end"];
const POSED: &[&str] = &["begin", "pose begin", "pose end", "end"];

const fn gesture(mode: i32, acts: &'static [Act], log: &'static [&'static str]) -> Gesture {
    Gesture {
        mode,
        held: &[],
        acts,
        log,
    }
}

#[test]
fn every_camera_drag_begins_once_and_ends_once() {
    use Act::{CloseArea, Down, Leave, To, Up};
    on_ui_thread(|| {
        let rows = [
            gesture(0, &[Down(LEFT), Up(LEFT)], ONE),
            gesture(0, &[Down(MIDDLE), Up(MIDDLE)], ONE),
            gesture(1, &[Down(RIGHT), Up(RIGHT)], ONE),
            gesture(0, &[Down(RIGHT), Up(RIGHT)], &[]),
            gesture(0, &[Down(MIDDLE), Down(LEFT), Up(LEFT), Up(MIDDLE)], TWO),
            gesture(1, &[Down(RIGHT), Down(LEFT), Up(LEFT), Up(RIGHT)], TWO),
            gesture(1, &[Down(LEFT), Down(MIDDLE), Down(RIGHT), Up(LEFT)], ONE),
            Gesture {
                mode: 0,
                held: &[Key::Alt],
                acts: &[Down(LEFT), Up(LEFT)],
                log: POSED,
            },
            Gesture {
                mode: 0,
                held: &[Key::Control, Key::Shift],
                acts: &[Down(LEFT), Up(LEFT)],
                log: POSED,
            },
            Gesture {
                mode: 3,
                held: &[Key::Alt],
                acts: &[Down(LEFT), Up(LEFT)],
                log: ONE,
            },
            gesture(0, &[Down(LEFT), Leave], ONE),
            gesture(0, &[Down(LEFT), CloseArea, To(510.0), Up(LEFT)], ONE),
            gesture(0, &[Up(MIDDLE)], &[]),
        ];
        for (index, row) in rows.iter().enumerate() {
            run_gesture(index + 1, row);
        }
    });
}

#[test]
fn a_drag_hides_the_readout_and_the_diagnostics() {
    on_ui_thread(|| {
        for button in [LEFT, MIDDLE, RIGHT] {
            let ui = picture(1);
            let solid = ui.global::<SolidPreviewModel>();
            let pointer = Pointer { ui: &ui };
            pointer.to(500.0, 350.0);
            solid.set_hover_text("P1".into());
            solid.set_diagram_hover_text("C2".into());
            let invalidated = Calls::<()>::default();
            let sink = invalidated.sink();
            ui.global::<OpticalModel>()
                .on_invalidate(move || sink(()));
            pointer.down(button);
            assert_eq!(solid.get_hover_text(), "", "{button:?}");
            assert_eq!(solid.get_diagram_hover_text(), "", "{button:?}");
            assert_eq!(invalidated.take().len(), 1, "{button:?}");
        }

        let ui = picture(0);
        grab_handles(&ui);
        let solid = ui.global::<SolidPreviewModel>();
        let pointer = Pointer { ui: &ui };
        pointer.to(500.0, 350.0);
        solid.set_hover_text("P1".into());
        solid.set_diagram_hover_text("C2".into());
        let invalidated = Calls::<()>::default();
        let sink = invalidated.sink();
        ui.global::<OpticalModel>()
            .on_invalidate(move || sink(()));
        pointer.down(LEFT);
        assert_eq!(solid.get_hover_text(), "");
        assert_eq!(solid.get_diagram_hover_text(), "");
        assert_eq!(invalidated.take().len(), 0, "a handle press");
    });
}

/// The camera motion callbacks: orbit, pan, light, pose.
struct Motion([Calls<(f32, f32)>; 4]);

impl Motion {
    fn watch(ui: &SolidViewportUnit) -> Self {
        let calls = <[Calls<(f32, f32)>; 4]>::default();
        let viewport = ui.global::<ViewportModel>();
        let sink = calls[0].sink();
        viewport.on_camera_orbit(move |x, y| sink((x, y)));
        let sink = calls[1].sink();
        viewport.on_camera_pan(move |x, y| sink((x, y)));
        let sink = calls[2].sink();
        viewport.on_light_move(move |x, y| sink((x, y)));
        let sink = calls[3].sink();
        viewport.on_stone_pose_drag(move |x, y| sink((x, y)));
        Self(calls)
    }

    fn take(&self) -> [Vec<(f32, f32)>; 4] {
        self.0.each_ref().map(Calls::take)
    }
}

/// The lists of `Motion::take` with `step` in the list `kind` and nothing elsewhere.
fn only(kind: usize, step: (f32, f32)) -> [Vec<(f32, f32)>; 4] {
    std::array::from_fn(|index| if index == kind { vec![step] } else { Vec::new() })
}

#[test]
fn a_tapped_second_button_does_not_stop_a_drag() {
    on_ui_thread(|| {
        let rows: [(i32, PointerEventButton, PointerEventButton, &[Key], usize); 6] = [
            (0, LEFT, RIGHT, &[], 0),
            (0, LEFT, MIDDLE, &[], 0),
            (0, MIDDLE, RIGHT, &[], 1),
            (1, RIGHT, MIDDLE, &[], 2),
            (0, LEFT, RIGHT, &[Key::Alt], 3),
            (0, LEFT, RIGHT, &[Key::Control], 1),
        ];
        for (row, (mode, held, tapped, keys, kind)) in rows.into_iter().enumerate() {
            let ui = picture(mode);
            let motion = Motion::watch(&ui);
            let pointer = Pointer { ui: &ui };
            pointer.to(500.0, 350.0);
            with_keys(&ui, keys, &|| {
                pointer.down(held);
                pointer.to(510.0, 350.0);
                assert_eq!(motion.take(), only(kind, (10.0, 0.0)), "row {row}");
                pointer.down(tapped);
                pointer.up(tapped);
                pointer.to(530.0, 346.0);
                assert_eq!(motion.take(), only(kind, (20.0, -4.0)), "row {row}");
                pointer.up(held);
                pointer.to(560.0, 350.0);
                assert_eq!(motion.take(), <[Vec<(f32, f32)>; 4]>::default(), "row {row}");
            });
        }
    });
}

#[test]
fn a_tapped_second_button_does_not_stop_a_diagram_pan() {
    on_ui_thread(|| {
        let ui = picture(3);
        ui.global::<SolidPreviewModel>().set_has_diagram(true);
        pump(0);
        let pointer = Pointer { ui: &ui };
        pointer.to(500.0, 350.0);
        pointer.turn(100.0);
        let x = || {
            find_id(&ui, "SolidViewportLayers::diagram_picture")
                .absolute_position()
                .x
        };
        pointer.down(LEFT);
        pointer.to(490.0, 350.0);
        pointer.down(RIGHT);
        pointer.up(RIGHT);
        let tapped = x();
        pointer.to(470.0, 346.0);
        let moved = x();
        assert!((moved - tapped + 20.0).abs() < 0.01, "{tapped} to {moved}");
        pointer.up(LEFT);
        pointer.to(440.0, 350.0);
        assert!((x() - moved).abs() < 0.01, "after the release");
    });
}

#[test]
fn a_drag_after_a_tap_ends_at_the_edge() {
    on_ui_thread(|| {
        for (mode, held, tapped) in [(0, LEFT, RIGHT), (0, MIDDLE, RIGHT), (1, RIGHT, MIDDLE)] {
            for tap in [true, false] {
                let ui = picture(mode);
                let motion = Motion::watch(&ui);
                let ended = Calls::<()>::default();
                let sink = ended.sink();
                ui.global::<ViewportModel>()
                    .on_camera_drag_end(move || sink(()));
                let pointer = Pointer { ui: &ui };
                pointer.to(500.0, 350.0);
                pointer.down(held);
                if tap {
                    pointer.down(tapped);
                    pointer.up(tapped);
                }
                pointer.to(520.0, 350.0);
                pointer.leave();
                let _before = motion.take();
                pointer.to(400.0, 300.0);
                pointer.to(420.0, 300.0);
                let row = format!("mode {mode}, {held:?}, tapped {tap}");
                assert_eq!(motion.take(), <[Vec<(f32, f32)>; 4]>::default(), "{row}");
                assert_eq!(ended.take().len(), 1, "{row}");
            }
        }
    });
}

/// Writes the name of every callback a motion of the pointer can reach into `log`.
fn watch_owners(ui: &SolidViewportUnit, log: &Calls<&'static str>) {
    let manipulate = ui.global::<ManipulateModel>();
    let sink = log.sink();
    manipulate.on_drag_move(move |_, _, fine| {
        sink(if fine { "handle drag, fine" } else { "handle drag" });
    });
    let sink = log.sink();
    manipulate.on_slice_move(move |_, _| sink("slice"));
    let sink = log.sink();
    manipulate.on_pick_hover(move |_, _| sink("pick hover"));
    let sink = log.sink();
    manipulate.on_handle_hover(move |_, _| sink("handle hover"));
    let axis = ui.global::<CrystalAxisModel>();
    let sink = log.sink();
    axis.on_drag_move(move |_, _| sink("axis drag"));
    let sink = log.sink();
    axis.on_hover(move |_, _| sink("axis hover"));
    let solid = ui.global::<SolidPreviewModel>();
    let sink = log.sink();
    solid.on_facet_hover(move |_, _| sink("facet hover"));
    let sink = log.sink();
    solid.on_diagram_facet_hover(move |_, _| sink("diagram hover"));
    let sink = log.sink();
    ui.global::<ViewportModel>()
        .on_camera_orbit(move |_, _| sink("orbit"));
}

/// Handles and axis controls on screen, neither of them under the pointer.
fn show_controls(ui: &SolidViewportUnit) {
    ui.global::<ManipulateModel>().set_handles_visible(true);
    ui.global::<ManipulateModel>().on_handle_hit_test(|_, _| -1);
    ui.global::<CrystalAxisModel>().set_overlay_visible(true);
    ui.global::<CrystalAxisModel>().on_hit_test(|_, _| -1);
    pump(0);
}

/// One row of who gets a motion: the view mode, what is set up, whether the left button goes
/// down first, the keys held and the callbacks reached.
struct Owner {
    mode: i32,
    set_up: fn(&SolidViewportUnit),
    press: bool,
    held: &'static [Key],
    reached: &'static [&'static str],
}

const fn owner(
    mode: i32,
    set_up: fn(&SolidViewportUnit),
    press: bool,
    reached: &'static [&'static str],
) -> Owner {
    Owner {
        mode,
        set_up,
        press,
        held: &[],
        reached,
    }
}

const fn nothing(_: &SolidViewportUnit) {}

fn slice_mode(ui: &SolidViewportUnit) {
    ui.global::<ManipulateModel>().set_slice_mode(true);
}

fn pick_mode(ui: &SolidViewportUnit) {
    ui.global::<ManipulateModel>().set_pick_mode(true);
}

fn foreign_design(ui: &SolidViewportUnit) {
    show_controls(ui);
    ui.global::<ViewportModel>().set_view_owner(2);
}

#[test]
fn a_move_goes_to_exactly_one_owner() {
    on_ui_thread(|| {
        let rows = [
            Owner {
                mode: 0,
                set_up: grab_handles,
                press: true,
                held: &[Key::Shift],
                reached: &["handle drag, fine"],
            },
            owner(0, grab_handles, true, &["handle drag"]),
            owner(0, grab_axis, true, &["axis drag"]),
            owner(0, slice_mode, true, &["slice"]),
            owner(0, nothing, true, &["orbit"]),
            owner(0, pick_mode, false, &["pick hover"]),
            owner(
                0,
                show_controls,
                false,
                &["axis hover", "facet hover", "handle hover"],
            ),
            owner(3, nothing, false, &["diagram hover"]),
            owner(0, foreign_design, false, &[]),
        ];
        for (index, row) in rows.iter().enumerate() {
            let ui = picture(row.mode);
            (row.set_up)(&ui);
            pump(0);
            let pointer = Pointer { ui: &ui };
            pointer.to(500.0, 350.0);
            let log = Calls::<&'static str>::default();
            with_keys(&ui, row.held, &|| {
                if row.press {
                    pointer.down(LEFT);
                }
                watch_owners(&ui, &log);
                pointer.to(510.0, 360.0);
            });
            let mut reached = log.take();
            reached.sort_unstable();
            assert_eq!(reached, row.reached, "row {}", index + 1);
        }
    });
}

#[test]
fn the_diagnostics_follow_the_pointer_also_during_a_drag() {
    on_ui_thread(|| {
        let ui = picture(1);
        let optical = ui.global::<OpticalModel>();
        let hovered = Calls::<(f32, f32)>::default();
        let sink = hovered.sink();
        optical.on_hover(move |x, y| sink((x, y)));
        optical.set_enabled(true);
        pump(0);
        let pointer = Pointer { ui: &ui };
        let close = |wanted: (f32, f32)| {
            let calls = hovered.take();
            assert_eq!(calls.len(), 1, "{calls:?}");
            let (x, y) = calls[0];
            assert!(
                (x - wanted.0).abs() < 0.001 && (y - wanted.1).abs() < 0.001,
                "{calls:?}"
            );
        };
        pointer.to(500.0, 350.0);
        close((0.5, 0.5));
        pointer.down(LEFT);
        pointer.to(500.0, 490.0);
        close((0.5, 0.7));
        pointer.up(LEFT);
        let _release = hovered.take();

        optical.set_enabled(false);
        pointer.to(500.0, 350.0);
        assert!(hovered.take().is_empty(), "switched off");

        optical.set_enabled(true);
        ui.global::<SolidPreviewModel>().set_view_mode(0);
        pump(0);
        pointer.to(520.0, 350.0);
        assert!(hovered.take().is_empty(), "no path-traced picture");
    });
}
