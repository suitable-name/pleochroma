//! Escape on the picture: one thing ends at each press, in the order of `EscapeLadder`.

use crate::viewport::{Pointer, picture};
use pleochroma_cut_ui_units::{
    Calls, CrystalAxisModel, EditorModel, EditorTierItem, EscapeLadder, ManipulateModel,
    SolidPreviewModel, SolidViewportUnit, ViewportModel, on_ui_thread, pump,
};
use slint::{
    ComponentHandle as _, ModelRc, SharedString, VecModel,
    platform::{Key, PointerEventButton, WindowEvent},
};

const LEFT: PointerEventButton = PointerEventButton::Left;

/// The editor's picture in `mode` with three tiers and tier `selected` of them.
fn with_tiers(mode: i32, selected: i32) -> SolidViewportUnit {
    let ui = picture(mode);
    let editor = ui.global::<EditorModel>();
    let tiers = vec![EditorTierItem::default(); 3];
    editor.set_tiers(ModelRc::new(VecModel::from(tiers)));
    editor.set_selected_tier_index(selected);
    pump(0);
    ui
}

/// Clicks the picture once, which gives it the keyboard.
fn take_keyboard(ui: &SolidViewportUnit) {
    let pointer = Pointer { ui };
    pointer.to(500.0, 350.0);
    pointer.down(LEFT);
    pointer.up(LEFT);
    pump(600);
}

fn escape(ui: &SolidViewportUnit) {
    let text = SharedString::from(Key::Escape);
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    pump(0);
}

/// Presses Escape and names what it changed first hand: the calls, the panel, the popover and
/// the selection.
fn pressed(ui: &SolidViewportUnit, log: &Calls<&'static str>) -> Vec<&'static str> {
    let preview = ui.global::<SolidPreviewModel>();
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    let panel = preview.get_diagram_enlarged_panel();
    let popover = viewport.get_figures_help_open();
    let tier = editor.get_selected_tier_index();
    escape(ui);
    let mut changed = log.take();
    if preview.get_diagram_enlarged_panel() != panel {
        changed.push("panel");
    }
    if viewport.get_figures_help_open() != popover {
        changed.push("popover");
    }
    if editor.get_selected_tier_index() != tier {
        changed.push("selection");
    }
    changed
}

/// Logs the keys the picture hands on.
fn watch_fall_through(ui: &SolidViewportUnit) -> Calls<&'static str> {
    let log = Calls::<&'static str>::default();
    let sink = log.sink();
    ui.on_fell_through(move |_| sink("fell through"));
    log
}

#[test]
fn the_ladder_closes_what_lies_on_top_first() {
    on_ui_thread(|| {
        // View mode, panel and popover before; the answer, panel and popover after.
        let rows = [
            (3, 1, true, true, -1, true),
            (3, -1, true, true, -1, false),
            (3, -1, false, false, -1, false),
            (0, 1, true, true, 1, false),
            (0, 1, false, false, 1, false),
        ];
        for (mode, panel, popover, answer, panel_after, popover_after) in rows {
            let ui = picture(mode);
            let preview = ui.global::<SolidPreviewModel>();
            let viewport = ui.global::<ViewportModel>();
            preview.set_diagram_enlarged_panel(panel);
            viewport.set_figures_help_open(popover);
            pump(0);
            let row = format!("mode {mode}, panel {panel}, popover {popover}");
            let ladder = ui.global::<EscapeLadder>();
            assert_eq!(ladder.invoke_close_overlay(), answer, "{row}");
            assert_eq!(preview.get_diagram_enlarged_panel(), panel_after, "{row}");
            assert_eq!(viewport.get_figures_help_open(), popover_after, "{row}");
        }

        let ui = picture(0);
        let ladder = ui.global::<EscapeLadder>();
        let editor = ui.global::<EditorModel>();
        for (tier, answer) in [(2, true), (0, true), (-1, false)] {
            editor.set_selected_tier_index(tier);
            assert_eq!(ladder.invoke_clear_selection(), answer, "tier {tier}");
            assert_eq!(editor.get_selected_tier_index(), -1, "tier {tier}");
        }
        editor.set_selected_tier_index(2);
        ui.global::<ManipulateModel>().set_provisional_active(true);
        assert!(!ladder.invoke_clear_selection(), "a facet waits");
        assert_eq!(editor.get_selected_tier_index(), 2);
    });
}

#[test]
fn escape_in_the_picture_ends_one_thing_at_a_time() {
    on_ui_thread(|| {
        let ui = with_tiers(0, -1);
        take_keyboard(&ui);
        ui.global::<EditorModel>().set_selected_tier_index(1);
        let log = watch_fall_through(&ui);
        let axis = ui.global::<CrystalAxisModel>();
        let model = ui.global::<ManipulateModel>();
        let (sink, weak) = (log.sink(), ui.as_weak());
        axis.on_drag_cancel(move || {
            sink("axis drag cancelled");
            if let Some(ui) = weak.upgrade() {
                ui.global::<CrystalAxisModel>().set_dragging(false);
            }
        });
        let (sink, weak) = (log.sink(), ui.as_weak());
        model.on_slice_discard(move || {
            sink("discard");
            if let Some(ui) = weak.upgrade() {
                ui.global::<ManipulateModel>().set_provisional_active(false);
            }
        });
        let sink = log.sink();
        model.on_pick_toggled(move || sink("pick toggled"));
        let sink = log.sink();
        model.on_slice_toggled(move || sink("slice toggled"));
        axis.set_dragging(true);
        ui.global::<ViewportModel>().set_figures_help_open(true);
        model.set_pick_mode(true);
        model.set_provisional_active(true);
        model.set_slice_mode(true);
        pump(0);

        let steps: [&[&str]; 8] = [
            &["axis drag cancelled"],
            &["popover"],
            &["pick toggled"],
            &["discard"],
            &["slice toggled"],
            &["selection"],
            &["fell through"],
            &["fell through"],
        ];
        for (step, wanted) in steps.into_iter().enumerate() {
            assert_eq!(pressed(&ui, &log), wanted, "press {step}");
        }
        assert!(!model.get_pick_mode() && !model.get_slice_mode());
        assert_eq!(ui.global::<EditorModel>().get_selected_tier_index(), -1);

        let ui = with_tiers(3, -1);
        take_keyboard(&ui);
        ui.global::<EditorModel>().set_selected_tier_index(1);
        ui.global::<SolidPreviewModel>().set_diagram_enlarged_panel(1);
        ui.global::<ViewportModel>().set_figures_help_open(true);
        pump(0);
        let log = watch_fall_through(&ui);
        let steps: [&[&str]; 4] = [&["panel"], &["popover"], &["selection"], &["fell through"]];
        for (step, wanted) in steps.into_iter().enumerate() {
            assert_eq!(pressed(&ui, &log), wanted, "Diagram press {step}");
        }
    });
}

#[test]
fn a_handle_drag_and_a_slice_line_are_cancelled_before_anything_else() {
    on_ui_thread(|| {
        let ui = picture(0);
        let model = ui.global::<ManipulateModel>();
        model.set_handles_visible(true);
        model.on_handle_hit_test(|_, _| 0);
        let weak = ui.as_weak();
        model.on_drag_begin(move |_, _, _| {
            if let Some(ui) = weak.upgrade() {
                ui.global::<ManipulateModel>().set_dragging(true);
            }
        });
        pump(0);
        let cancelled = Calls::<()>::default();
        let sink = cancelled.sink();
        model.on_drag_cancel(move || sink(()));
        let pointer = Pointer { ui: &ui };
        pointer.to(500.0, 350.0);
        pointer.down(LEFT);
        ui.global::<ViewportModel>().set_figures_help_open(true);
        pump(0);
        escape(&ui);
        assert_eq!(cancelled.take().len(), 1);
        assert!(ui.global::<ViewportModel>().get_figures_help_open());

        let ui = picture(0);
        let model = ui.global::<ManipulateModel>();
        model.set_slice_mode(true);
        pump(0);
        let cancelled = Calls::<()>::default();
        let sink = cancelled.sink();
        model.on_slice_cancel(move || sink(()));
        let pointer = Pointer { ui: &ui };
        pointer.to(500.0, 350.0);
        pointer.down(LEFT);
        let viewport = ui.global::<ViewportModel>();
        viewport.set_figures_help_open(true);
        pump(0);
        escape(&ui);
        assert_eq!(cancelled.take().len(), 1);
        assert!(viewport.get_figures_help_open());
        escape(&ui);
        assert!(!viewport.get_figures_help_open());
        assert!(model.get_slice_mode(), "the popover lies over the tool");
        assert_eq!(cancelled.take().len(), 0);
    });
}

#[test]
fn escape_over_another_design_keeps_the_editors_selection() {
    on_ui_thread(|| {
        // View owner and popover; the tier and the fall-through after one Escape.
        let rows = [
            (2, false, 2, true),
            (3, false, 2, true),
            (0, false, 2, true),
            (2, true, 2, false),
            (1, false, -1, false),
        ];
        for (owner, popover, tier, falls) in rows {
            let ui = with_tiers(0, 2);
            ui.global::<ViewportModel>().set_view_owner(owner);
            pump(0);
            take_keyboard(&ui);
            ui.global::<ViewportModel>().set_figures_help_open(popover);
            pump(0);
            let log = watch_fall_through(&ui);
            escape(&ui);
            let row = format!("owner {owner}, popover {popover}");
            let editor = ui.global::<EditorModel>();
            assert_eq!(editor.get_selected_tier_index(), tier, "{row}");
            assert_eq!(!log.take().is_empty(), falls, "{row}");
            assert!(!ui.global::<ViewportModel>().get_figures_help_open(), "{row}");
            assert!(!ui.global::<EscapeLadder>().invoke_clear_selection(), "{row}");
        }
    });
}
