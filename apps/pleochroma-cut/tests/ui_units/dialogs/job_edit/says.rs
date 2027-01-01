//! What the material rows and the fields say.

use super::*;

#[test]
fn a_material_row_says_why_it_cannot_be_ticked() {
    on_ui_thread(|| {
        let (ui, _rows) = copy_unit();
        let copy = ui.global::<JobCopyModel>();
        let toggled = Calls::<String>::default();
        let note = toggled.sink();
        copy.on_toggle(move |name| note(name.to_string()));
        pump(0);
        let row = |label: &str| find(&ui, AccessibleRole::Checkbox, label);
        let says = |label: &str| row(label).accessible_description().unwrap_or_default();

        assert_eq!(row("Quartz, this job").accessible_enabled(), Some(false));
        assert_eq!(says("Quartz, this job"), "This job has this material already.");
        assert_ne!(row("Ruby").accessible_enabled(), Some(false));
        assert_eq!(says("Ruby"), "Tick this material to copy the job to it.");
        assert_eq!(row("Ruby").accessible_checked(), Some(false));
        let search = find(&ui, AccessibleRole::TextInput, "Search Materials");
        assert_eq!(
            search.accessible_description().as_deref(),
            Some("Narrow the list to the materials whose name contains this text.")
        );

        click(&row("Quartz, this job"));
        pump(600);
        click(&row("Ruby"));
        pump(600);
        keys(&ui, "Space");
        assert_eq!(toggled.take(), ["Ruby", "Ruby"]);

        copy.set_busy(true);
        pump(0);
        assert_eq!(row("Ruby").accessible_enabled(), Some(false));
        assert_eq!(says("Ruby"), "The copies are being made.");
        keys(&ui, "Space");
        click(&row("Ruby"));
        assert_eq!(toggled.take(), [] as [String; 0]);
    });
}

#[test]
fn every_field_of_edit_render_job_says_what_it_is_for() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        job.set_open(true);
        job.set_size_preset(2);
        let says = |role: AccessibleRole, label: &str| {
            find(&ui, role, label)
                .accessible_description()
                .unwrap_or_default()
                .to_string()
        };
        let field = |label: &str| says(AccessibleRole::TextInput, label);
        let number = |label: &str| says(AccessibleRole::Spinbox, label);

        pump(0);
        assert_eq!(
            field("File Name"),
            "The name of the finished picture. .png is added when it is missing."
        );
        assert_eq!(field("Label"), "The job's name in the list.");
        assert_eq!(
            number("Width in Pixels"),
            "The width of the picture in pixels."
        );
        assert_eq!(
            number("Height in Pixels"),
            "The height of the picture in pixels."
        );

        job.set_is_video(true);
        pump(0);
        assert_eq!(
            field("Video Name"),
            "The name of the frame folder and of the finished video."
        );
        assert_eq!(
            number("Width in Pixels"),
            "The width of the picture in pixels. A video needs an even number."
        );
        assert_eq!(
            number("Height in Pixels"),
            "The height of the picture in pixels. A video needs an even number."
        );
        assert_eq!(
            number("Start Angle in Degrees"),
            "The tilt angle the sweep starts at, from -90 to 90 degrees."
        );
        assert_eq!(
            number("End Angle in Degrees"),
            "The tilt angle the sweep ends at, from -90 to 90 degrees."
        );

        job.set_is_video(false);
        job.set_is_ray(true);
        pump(0);
        assert_eq!(
            says(AccessibleRole::Checkbox, "Fire"),
            "Trace the colors of the light separately, so that the stone shows its fire."
        );
    });
}
