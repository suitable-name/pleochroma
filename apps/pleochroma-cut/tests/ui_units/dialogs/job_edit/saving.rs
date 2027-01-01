//! The save buttons, the axis chips and the refused state of the Edit Render Job dialog.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, JobEditDialogUnit, JobEditModel, click, exists, find, on_ui_thread, pump,
};
use slint::ComponentHandle as _;

#[test]
fn both_save_buttons_of_the_job_editor_save_their_own_way() {
    const LONG_RUN: &str = "This is a long run. Press once to confirm";
    const NOTE: &str = "This is a long run: 3601 frames.";
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        let saves = Calls::<bool>::default();
        job.on_save(saves.sink());
        job.set_open(true);
        job.set_can_save(true);
        job.set_can_save_as_new(true);
        pump(0);
        let button = |label: &str| find(&ui, AccessibleRole::Button, label);
        click(&button("Save Changes"));
        pump(600);
        click(&button("Save as New Job"));
        pump(600);
        assert_eq!(saves.take(), [false, true]);
        assert!(!exists(&ui, NOTE));

        job.set_save_needs_confirmation(true);
        job.set_save_as_new_needs_confirmation(true);
        job.set_long_run_note(NOTE.into());
        pump(0);
        assert!(exists(&ui, NOTE));
        for label in ["Save Changes", "Save as New Job"] {
            let said = button(label).accessible_description().unwrap_or_default();
            assert!(said.starts_with(LONG_RUN), "{label}: {said}");
        }

        job.set_measuring_curves(true);
        pump(0);
        assert_eq!(button("Save Changes").accessible_enabled(), Some(false));
        assert_ne!(button("Save as New Job").accessible_enabled(), Some(false));

        job.set_can_save(false);
        job.set_can_save_as_new(false);
        pump(0);
        for label in ["Save Changes", "Save as New Job"] {
            assert_eq!(button(label).accessible_enabled(), Some(false), "{label}");
            click(&button(label));
            pump(600);
        }
        assert_eq!(saves.take(), [] as [bool; 0]);

        job.set_long_run_note("".into());
        pump(0);
        assert!(!exists(&ui, NOTE));
    });
}

#[test]
fn the_axis_chips_say_how_the_order_works() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        let edits = Calls::<()>::default();
        let sink = edits.sink();
        job.on_edited(move || sink(()));
        job.set_open(true);
        pump(0);
        let chips = [
            "0\u{b0} (length)",
            "45\u{b0}",
            "90\u{b0} (width)",
            "135\u{b0}",
        ];
        assert!(!exists(&ui, chips[1]));

        job.set_is_video(true);
        pump(0);
        for label in chips {
            let chip = find(&ui, AccessibleRole::Button, label);
            let said = chip.accessible_description().unwrap_or_default();
            assert!(said.contains("keep their stored order"), "{label}: {said}");
            click(&chip);
            pump(600);
        }
        let axes = [
            job.get_axis_0(),
            job.get_axis_1(),
            job.get_axis_2(),
            job.get_axis_3(),
        ];
        assert_eq!(axes, [true; 4]);
        assert_eq!(edits.take().len(), 4);
    });
}

#[test]
fn a_refused_job_keeps_its_form() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        let loads = Calls::<()>::default();
        let sink = loads.sink();
        job.on_load_again(move || sink(()));
        job.set_open(true);
        job.set_message("This job changed while you were editing.".into());
        job.set_refused(true);
        pump(0);
        assert!(exists(&ui, "Label"));
        click(&find(&ui, AccessibleRole::Button, "Load the Job Again"));
        assert_eq!(loads.take().len(), 1);

        job.set_refused(false);
        job.set_message("".into());
        pump(0);
        assert!(!exists(&ui, "Load the Job Again"));
        assert!(exists(&ui, "Label"));
    });
}
