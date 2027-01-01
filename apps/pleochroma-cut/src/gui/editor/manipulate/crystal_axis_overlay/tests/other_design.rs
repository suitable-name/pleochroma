//! A held axis handle when the design is edited or replaced underneath it.

use super::*;
use crate::{MessageModel, gui::editor::manipulate::tests::stage::brilliant};

/// A Tanzanite stage with the axis set for this stone at tilt 50 and azimuth 60.
fn oriented_stage() -> Stage {
    let stage = Stage::new("Tanzanite");
    let axis = stage.ui.global::<CrystalAxisModel>();
    axis.set_show_axis(true);
    let settings = stage.ui.global::<SettingsModel>();
    settings.set_c_axis_override_enabled(true);
    settings.set_c_axis_tilt_deg(50.0);
    settings.set_c_axis_azimuth_deg(60.0);
    axis.invoke_overlay_changed();
    stage
}

/// Presses the Crystal Axis handle and answers where it was pressed.
fn press_handle(stage: &Stage) -> (f32, f32) {
    let axis = stage.ui.global::<CrystalAxisModel>();
    let tip = (axis.get_axis_tip_x(), axis.get_axis_tip_y());
    axis.invoke_drag_begin(0, tip.0, tip.1);
    tip
}

/// [`oriented_stage`] with the Crystal Axis handle held, and where it was pressed.
fn held() -> (Stage, (f32, f32)) {
    let stage = oriented_stage();
    let tip = press_handle(&stage);
    assert!(stage.ui.global::<CrystalAxisModel>().get_dragging());
    (stage, tip)
}

/// Sets the controls' angles, as the panel refresh of another design does.
fn set_angles(stage: &Stage, tilt: f32, azimuth: f32) {
    let settings = stage.ui.global::<SettingsModel>();
    settings.set_c_axis_tilt_deg(tilt);
    settings.set_c_axis_azimuth_deg(azimuth);
}

/// Whether the override is on, and the tilt and azimuth of the controls.
fn controls(stage: &Stage) -> (bool, f32, f32) {
    let settings = stage.ui.global::<SettingsModel>();
    (
        settings.get_c_axis_override_enabled(),
        settings.get_c_axis_tilt_deg(),
        settings.get_c_axis_azimuth_deg(),
    )
}

/// Records every commit of the stone effects that is asked for from now on.
fn commits(stage: &Stage) -> Calls<()> {
    let calls = Calls::default();
    let sink = calls.sink();
    stage
        .ui
        .global::<SettingsModel>()
        .on_stone_effects_edited(move || sink(()));
    calls
}

/// An edit of the design that is not the drag's own.
fn edit_from_outside(stage: &Stage) {
    stage
        .ctx
        .state
        .borrow_mut()
        .set_tier_angle(5, -40.0, Duration::from_secs(9))
        .expect("an edit from outside");
}

/// How the held handle goes on.
#[derive(Clone, Copy, Debug)]
enum Next {
    /// A pointer move and then the release.
    Move,
    Escape,
    Release,
}

#[test]
fn an_axis_drag_writes_nothing_into_a_design_opened_meanwhile() {
    for next in [Next::Move, Next::Escape, Next::Release] {
        on_ui_thread(move || {
            let (stage, tip) = held();
            let mut other = brilliant();
            other.tiers[2].angle_deg = 30.0;
            other.material.name = Some("Tanzanite".to_owned());
            stage.open_another(other);
            set_angles(&stage, 20.0, 10.0);
            let asked = commits(&stage);
            let axis = stage.ui.global::<CrystalAxisModel>();

            match next {
                Next::Move => {
                    axis.invoke_drag_move(tip.0 + 40.0, tip.1);
                    axis.invoke_drag_end();
                }
                Next::Escape => axis.invoke_drag_cancel(),
                Next::Release => axis.invoke_drag_end(),
            }

            assert_eq!(controls(&stage), (true, 20.0, 10.0), "{next:?}");
            assert_eq!(asked.take().len(), 0, "{next:?}");
            assert!(!axis.get_dragging(), "{next:?}");
            assert_eq!(axis.get_hovered(), -1, "{next:?}");
            let hint = stage.ui.global::<ManipulateModel>().get_hint_text();
            assert_eq!(hint.as_str(), "", "{next:?}");
            assert!(!drag_is_held(), "{next:?}");
            let said = stage.ui.global::<MessageModel>();
            assert_eq!(said.get_rows().row_count(), 1, "{next:?}");
            assert_eq!(said.get_kind().as_str(), "info", "{next:?}");
            assert_eq!(
                said.get_text().as_str(),
                "Another design was opened during the drag, so the drag stopped.",
                "{next:?}"
            );
        });
    }
}

#[test]
fn an_axis_drag_stops_on_an_edit_that_is_not_its_own() {
    for next in [Next::Escape, Next::Move] {
        on_ui_thread(move || {
            let (stage, tip) = held();
            edit_from_outside(&stage);
            set_angles(&stage, 20.0, 60.0);
            let asked = commits(&stage);
            let axis = stage.ui.global::<CrystalAxisModel>();

            match next {
                Next::Move => axis.invoke_drag_move(tip.0 + 40.0, tip.1),
                Next::Escape | Next::Release => axis.invoke_drag_cancel(),
            }

            assert_eq!(controls(&stage), (true, 20.0, 60.0), "{next:?}");
            assert_eq!(asked.take().len(), 0, "{next:?}");
            assert!(!drag_is_held(), "{next:?}");
            let said = stage.ui.global::<MessageModel>();
            assert_eq!(
                said.get_text().as_str(),
                text::DRAG_DESIGN_MOVED_TOAST,
                "{next:?}"
            );
        });
    }
    on_ui_thread(|| {
        let (stage, tip) = held();
        let axis = stage.ui.global::<CrystalAxisModel>();
        axis.invoke_drag_move(tip.0 + 40.0, tip.1);
        assert_ne!(controls(&stage), (true, 50.0, 60.0));
        axis.invoke_drag_cancel();
        assert_eq!(controls(&stage), (true, 50.0, 60.0));
        let said = stage.ui.global::<MessageModel>();
        assert_eq!(said.get_rows().row_count(), 0);
    });
}

#[test]
fn an_axis_press_waits_for_a_free_editor() {
    on_ui_thread(|| {
        let stage = oriented_stage();
        let axis = stage.ui.global::<CrystalAxisModel>();

        let busy = stage.ctx.state.borrow_mut();
        let tip = press_handle(&stage);
        drop(busy);
        assert!(!axis.get_dragging());
        assert!(!drag_is_held());

        press_handle(&stage);
        assert!(axis.get_dragging());
        assert!(drag_is_held());

        let busy = stage.ctx.state.borrow_mut();
        axis.invoke_drag_move(tip.0 + 40.0, tip.1);
        drop(busy);
        assert_ne!(controls(&stage), (true, 50.0, 60.0));
        assert!(drag_is_held());
        let said = stage.ui.global::<MessageModel>();
        assert_eq!(said.get_rows().row_count(), 0);
    });
}
