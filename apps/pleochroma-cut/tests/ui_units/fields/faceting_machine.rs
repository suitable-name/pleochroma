//! The Faceting Machine section: how far its sliders reach, and when the mast slider shows.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, FacetingMachineModel, FacetingMachineUnit, click, exists,
    find, on_ui_thread, pump,
};
use slint::ComponentHandle;

const CENTERED: &str = "Arm Points at the Lap Center";
const ASIDE: &str = "Mast to the Side";
const MAST: &str = "Mast Position in Millimeters";

/// The slider spoken as `label`.
fn slider(ui: &FacetingMachineUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Slider, label)
}

/// The pill labelled `label`.
fn pill(ui: &FacetingMachineUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::RadioButton, label)
}

/// Asserts which of the two arm pills is on, and that the mast slider is there exactly when the
/// centered arm is not.
#[track_caller]
fn assert_arm(ui: &FacetingMachineUnit, centered: bool, step: &str) {
    assert_eq!(exists(ui, "Mast Position"), !centered, "{step}: slider");
    assert_eq!(
        pill(ui, CENTERED).accessible_checked(),
        Some(centered),
        "{step}: {CENTERED}"
    );
    assert_eq!(
        pill(ui, ASIDE).accessible_checked(),
        Some(!centered),
        "{step}: {ASIDE}"
    );
}

/// Asserts that the mast stands at `expected` millimeters.
#[track_caller]
fn assert_mast(ui: &FacetingMachineUnit, expected: f32) {
    let mast = ui.global::<FacetingMachineModel>().get_mast_distance_mm();
    assert!(
        (mast - expected).abs() < 1e-3,
        "{mast} instead of {expected}"
    );
}

#[test]
fn the_sweep_radii_push_each_other() {
    on_ui_thread(|| {
        let ui = FacetingMachineUnit::new().expect("the unit");
        let model = ui.global::<FacetingMachineModel>();
        model.set_lap_radius_mm(100.0);
        model.set_sweep_preset(3);
        model.set_sweep_inner_mm(60.0);
        model.set_sweep_outer_mm(60.0);
        pump(0);

        let calls = Calls::<(f32, f32)>::default();
        let sink = calls.sink();
        let weak = ui.as_weak();
        model.on_value_changed(move || {
            if let Some(ui) = weak.upgrade() {
                let model = ui.global::<FacetingMachineModel>();
                sink((model.get_sweep_inner_mm(), model.get_sweep_outer_mm()));
            }
        });

        let inner = slider(&ui, "Sweep Inner Radius in Millimeters");
        let outer = slider(&ui, "Sweep Outer Radius in Millimeters");
        assert_eq!(
            inner.accessible_description().as_deref(),
            Some("The smallest radius of the lap the stone reaches, in millimeters.")
        );
        assert_eq!(
            outer.accessible_description().as_deref(),
            Some("The largest radius of the lap the stone reaches, in millimeters.")
        );
        inner.invoke_accessible_increment_action();
        outer.invoke_accessible_decrement_action();
        inner.invoke_accessible_decrement_action();
        outer.invoke_accessible_increment_action();

        assert_eq!(
            calls.take(),
            vec![(61.0, 61.0), (60.0, 60.0), (59.0, 60.0), (59.0, 61.0)]
        );
        assert_eq!(model.get_sweep_preset(), 3);
    });
}

#[test]
fn the_mast_slider_ends_at_the_lap() {
    on_ui_thread(|| {
        let ui = FacetingMachineUnit::new().expect("the unit");
        let model = ui.global::<FacetingMachineModel>();
        for (lap, up, down, end) in [(50.0, 80, 160, 50.0), (200.0, 200, 400, 150.0)] {
            model.set_lap_radius_mm(lap);
            model.set_mast_distance_mm(15.0);
            pump(0);
            let mast = slider(&ui, MAST);
            for _ in 0..up {
                mast.invoke_accessible_increment_action();
            }
            assert_mast(&ui, end);
            for _ in 0..down {
                mast.invoke_accessible_decrement_action();
            }
            assert_mast(&ui, -end);
        }
    });
}

#[test]
fn the_mast_slider_stays_while_it_passes_zero() {
    on_ui_thread(|| {
        let ui = FacetingMachineUnit::new().expect("the unit");
        let model = ui.global::<FacetingMachineModel>();
        model.set_lap_radius_mm(100.0);
        pump(0);
        assert_arm(&ui, true, "at the start");

        click(&pill(&ui, ASIDE));
        pump(0);
        assert_arm(&ui, false, "picked");
        assert_mast(&ui, 30.0);

        let mast = slider(&ui, MAST);
        for _ in 0..30 {
            mast.invoke_accessible_decrement_action();
        }
        pump(0);
        assert_mast(&ui, 0.0);
        assert_arm(&ui, false, "walked to zero");

        // What loading or resetting the numbers does.
        model.set_mast_aside(false);
        pump(0);
        assert_arm(&ui, true, "choice ended");

        model.set_mast_distance_mm(20.0);
        pump(0);
        assert_arm(&ui, false, "mast from the model");
        slider(&ui, MAST).invoke_accessible_decrement_action();
        pump(0);
        assert_arm(&ui, false, "stepped");
        model.set_mast_distance_mm(0.0);
        pump(0);
        assert_arm(&ui, false, "zero after a step");

        pump(600);
        click(&pill(&ui, CENTERED));
        pump(0);
        assert_arm(&ui, true, "centered picked");
        assert_mast(&ui, 0.0);
    });
}
