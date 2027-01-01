//! The Run line of the Optimize tab.

use super::*;

/// The open Run line is still open after another view and after the Simple interface.
#[test]
fn the_run_settings_stay_open_over_a_look_at_tune() {
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        ui.global::<PreferencesModel>().set_simple_mode(false);
        pump(0);
        let line = || find(&ui, AccessibleRole::Button, "Run Settings");
        click(&line());
        pump(600);
        assert_eq!(line().accessible_expanded(), Some(true));

        ui.global::<TuneModel>().set_active(true);
        pump(0);
        assert!(!exists(&ui, "Run Settings"));
        ui.global::<TuneModel>().set_active(false);
        pump(0);
        assert_eq!(line().accessible_expanded(), Some(true));

        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        assert!(!exists(&ui, "Run Settings"));
        ui.global::<PreferencesModel>().set_simple_mode(false);
        pump(600);
        assert_eq!(line().accessible_expanded(), Some(true));

        click(&line());
        pump(0);
        assert_eq!(line().accessible_expanded(), Some(false));
    });
}
