//! The pickers of the ray bounces: the note under the row, the quality preset and the published
//! ladder.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_cut_ui_units::{
    AccessibleRole, BouncesPickerUnit, Calls, ExportComputeAndBouncesUnit, ExportModel,
    PreferencesModel, SettingsModel, TiltVideoExportModel, TiltVideoQualityUnit, click, exists,
    find, on_ui_thread, pump,
};
use slint::{ComponentHandle, ModelRc, VecModel};

/// The note under the Ray Bounces row.
const BOUNCE_NOTE: &str = "On a graphics card this many bounces take much longer.";

/// Sets the build, this computer's engine choice and what serves the live view.
fn set_engines(settings: &SettingsModel<'_>, gpu_build: bool, local: i32, effective: i32) {
    settings.set_gpu_build(gpu_build);
    settings.set_local_compute_target_index(local);
    settings.set_live_compute_effective_index(effective);
}

/// The note shows from 64 bounces on, and only where a graphics card can take part.
#[test]
fn the_bounce_note_needs_many_bounces_and_a_graphics_card() {
    on_ui_thread(|| {
        let ui = BouncesPickerUnit::new().expect("the unit is built");
        let settings = ui.global::<SettingsModel>();
        settings.set_bounce_count(128);
        for (gpu_build, local, effective, expected) in [
            (false, 1, 0, false),
            (true, 0, 0, false),
            (true, 1, 0, true),
            (true, 2, 0, true),
            (false, 1, 1, true),
            (false, 0, 2, true),
        ] {
            set_engines(&settings, gpu_build, local, effective);
            pump(0);
            let row = format!("{gpu_build}, {local}, {effective}");
            assert_eq!(settings.get_graphics_card_may_trace(), expected, "{row}");
            assert_eq!(exists(&ui, BOUNCE_NOTE), expected, "{row}");
        }

        set_engines(&settings, true, 1, 0);
        for (count, shown) in [(24, false), (63, false), (64, true)] {
            settings.set_bounce_count(count);
            pump(0);
            assert_eq!(exists(&ui, BOUNCE_NOTE), shown, "{count}");
        }
    });
}

/// The note wraps inside the row's width instead of being cut off. `FixedTestFont` breaks no
/// lines, so the wrap itself is read from the source; a text that did not wrap would be as wide
/// as its sentence, past the unit's edge.
#[test]
fn the_bounce_note_is_whole() {
    on_ui_thread(|| {
        let ui = BouncesPickerUnit::new().expect("the unit is built");
        let settings = ui.global::<SettingsModel>();
        set_engines(&settings, true, 1, 0);
        settings.set_bounce_count(128);
        pump(0);
        let note = find(&ui, AccessibleRole::Text, BOUNCE_NOTE);
        let right = note.absolute_position().x + note.size().width;
        assert!(right <= 420.0, "{right}");
    });
    let file = source("ui/components/settings_dialog/bounces_picker.slint");
    assert!(file.code().contains("wrap: word-wrap"));
    assert!(!file.code().contains("overflow: elide"));
    assert!(!file
        .literals()
        .iter()
        .any(|literal| literal.text.contains("workgroup")));
}

/// A pressed rung replaces the "Custom" line and makes the quality preset Custom.
#[test]
fn a_picked_rung_makes_the_quality_custom() {
    on_ui_thread(|| {
        const CUSTOM: &str = "Custom (40 bounces)";
        let ui = BouncesPickerUnit::new().expect("the unit is built");
        let settings = ui.global::<SettingsModel>();
        settings.set_bounce_index(-1);
        settings.set_bounce_count(40);
        settings.set_quality_preset_index(0);
        let changed = Calls::<i32>::default();
        settings.on_bounces_changed(changed.sink());
        pump(0);
        assert!(exists(&ui, CUSTOM));

        click(&find(&ui, AccessibleRole::RadioButton, "64"));
        pump(0);
        assert!(!exists(&ui, CUSTOM));
        assert_eq!(settings.get_bounce_index(), 4);
        assert_eq!(settings.get_quality_preset_index(), 3);
        assert_eq!(changed.take(), [64]);
    });
}

/// Publishes a ladder that no source file holds.
fn publish_other_ladder(settings: &SettingsModel<'_>) {
    settings.set_bounce_ladder(ModelRc::new(VecModel::from(vec![5, 9, 77])));
}

/// The picker offers the published caps with the first one checked; pressing the last checks it.
fn press_the_last_cap<C: ComponentHandle>(ui: &C) {
    pump(0);
    for cap in ["5", "9", "77"] {
        let _ = find(ui, AccessibleRole::RadioButton, cap);
    }
    assert!(!exists(ui, "128"));
    let first = find(ui, AccessibleRole::RadioButton, "5");
    assert_eq!(first.accessible_checked(), Some(true));
    click(&find(ui, AccessibleRole::RadioButton, "77"));
    let last = find(ui, AccessibleRole::RadioButton, "77");
    assert_eq!(last.accessible_checked(), Some(true));
}

#[test]
fn every_bounce_picker_offers_the_published_ladder() {
    on_ui_thread(|| {
        let ui = BouncesPickerUnit::new().expect("the unit is built");
        let settings = ui.global::<SettingsModel>();
        publish_other_ladder(&settings);
        settings.set_bounce_index(0);
        settings.set_quality_preset_index(0);
        let changed = Calls::<i32>::default();
        settings.on_bounces_changed(changed.sink());
        press_the_last_cap(&ui);
        assert_eq!(settings.get_bounce_index(), 2);
        assert_eq!(settings.get_quality_preset_index(), 3);
        assert_eq!(changed.take(), [77]);
    });
    on_ui_thread(|| {
        let ui = ExportComputeAndBouncesUnit::new().expect("the unit is built");
        publish_other_ladder(&ui.global::<SettingsModel>());
        let export = ui.global::<ExportModel>();
        export.set_bounce_index(0);
        press_the_last_cap(&ui);
        assert_eq!(export.get_bounce_index(), 2);
    });
    on_ui_thread(|| {
        let ui = TiltVideoQualityUnit::new().expect("the unit is built");
        publish_other_ladder(&ui.global::<SettingsModel>());
        let tilt = ui.global::<TiltVideoExportModel>();
        tilt.set_selected_bounce_index(0);
        press_the_last_cap(&ui);
        assert_eq!(tilt.get_selected_bounce_index(), 2);

        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        for cap in ["5", "9", "77"] {
            assert!(!exists(&ui, cap), "{cap}");
        }
    });
}
