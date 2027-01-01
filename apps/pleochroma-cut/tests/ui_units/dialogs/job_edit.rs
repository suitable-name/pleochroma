//! The Edit Render Job dialog.

use pleochroma_cut_test_support::app_source::parts;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, CopyMaterialsDialogUnit, ElementHandle, JobCopyChoice, JobCopyModel,
    JobEditDialogUnit, JobEditModel, RemoteWorkerModel, SettingsModel, TiltVideoExportModel,
    TransferWords, click, exists, find, find_id, holds_focus, keys, on_ui_thread, pump, type_text,
};
use slint::{
    ComponentHandle as _, LogicalPosition, Model as _, ModelRc, SharedString, VecModel,
    platform::{PointerEventButton, WindowEvent},
};
use std::rc::Rc;

mod counts;
mod saving;
mod says;

/// The renderer row writes its caption, the renderer and "fixed for this job" once each.
#[test]
fn the_renderer_row_says_each_thing_once() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let model = ui.global::<JobEditModel>();
        model.set_open(true);
        model.set_title("Job 7".into());
        for (is_ray, family) in [(false, "Path-Traced"), (true, "Ray-Traced")] {
            model.set_is_ray(is_ray);
            pump(0);
            for text in ["Renderer", "fixed for this job", family] {
                let count = ElementHandle::find_by_accessible_label(&ui, text).count();
                assert_eq!(count, 1, "{text}");
            }
            let doubled = format!("Renderer {family}");
            let found = find_id(&ui, "JobEditDialogUnit::dialog")
                .query_descendants()
                .match_predicate(move |element| {
                    element
                        .accessible_label()
                        .is_some_and(|label| label.contains(&doubled))
                })
                .find_first();
            assert!(found.is_none(), "a text says the renderer twice");
        }
    });
}

#[test]
fn the_transfer_pills_of_a_job_use_the_list_too() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let model = ui.global::<JobEditModel>();
        model.set_open(true);
        model.set_compute_index(2);
        pump(0);
        let _ = find(&ui, AccessibleRole::RadioButton, "Full Data");
        click(&find(&ui, AccessibleRole::RadioButton, "Final Picture Only"));
        assert_eq!(model.get_transfer_index(), 1);
    });
    let written: Vec<_> = parts("ui/components/render_jobs/job_edit_dialog.slint")
        .iter()
        .flat_map(pleochroma_rules::SourceText::literals)
        .filter(|literal| literal.text == "Final Picture Only")
        .collect();
    assert!(written.is_empty(), "{written:?}");
}

#[test]
fn edit_render_job_shows_the_words_for_the_jobs_own_switch() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        ui.global::<RemoteWorkerModel>()
            .on_transfer_words(|compute, share, video| TransferWords {
                full_data: format!("full hint {compute} {share} {video}").into(),
                final_picture: format!("final hint {compute} {share} {video}").into(),
                full_data_note: format!("full note {compute} {share} {video}").into(),
                final_picture_note: format!("final note {compute} {share} {video}").into(),
            });
        let hint = |label: &str| {
            find(&ui, AccessibleRole::RadioButton, label).accessible_description()
        };

        job.set_open(true);
        job.set_remote_configured(true);
        job.set_is_ray(false);
        job.set_is_video(true);
        job.set_compute_index(2);
        job.set_contribute_local(false);
        pump(0);
        assert_eq!(
            hint("Final Picture Only").as_deref(),
            Some("final hint 2 false true")
        );
        assert_eq!(
            hint("Full Data").as_deref(),
            Some("full hint 2 false true")
        );

        job.set_contribute_local(true);
        job.set_is_video(false);
        job.set_compute_index(1);
        pump(0);
        assert_eq!(
            hint("Final Picture Only").as_deref(),
            Some("final hint 1 true false")
        );
        assert_eq!(
            hint("Full Data").as_deref(),
            Some("full hint 1 true false")
        );

        // A Ray-Traced job and a Local Only job have no Transfer row.
        job.set_is_ray(true);
        pump(0);
        assert!(!exists(&ui, "Final Picture Only"));
        job.set_is_ray(false);
        job.set_compute_index(0);
        pump(0);
        assert!(!exists(&ui, "Final Picture Only"));
    });
}

#[test]
fn edit_render_job_draws_one_line_about_the_coordinator() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        job.set_open(true);
        job.set_compute_index(1);
        job.set_remote_configured(false);
        job.set_remote_note("NOTE".into());
        ui.global::<RemoteWorkerModel>()
            .set_availability_reason("REASON".into());
        pump(0);
        let pill = |label: &str| find(&ui, AccessibleRole::RadioButton, label);

        assert!(exists(&ui, "NOTE"));
        assert!(!exists(
            &ui,
            "No remote worker is set up in the Settings. Rendering locally only."
        ));
        for label in ["Remote Only", "Local + Remote"] {
            assert_eq!(pill(label).accessible_enabled(), Some(false), "{label}");
            assert_eq!(
                pill(label).accessible_description().as_deref(),
                Some("REASON"),
                "{label}"
            );
        }
        assert_eq!(pill("Remote Only").accessible_checked(), Some(true));
        assert_ne!(pill("Local Only").accessible_enabled(), Some(false));

        click(&pill("Remote Only"));
        pump(600);
        click(&pill("Local Only"));
        assert_eq!(job.get_compute_index(), 0);

        job.set_remote_configured(true);
        job.set_remote_note("".into());
        pump(0);
        assert!(!exists(&ui, "NOTE"));
        for label in ["Remote Only", "Local + Remote"] {
            assert_ne!(pill(label).accessible_enabled(), Some(false), "{label}");
            assert_ne!(
                pill(label).accessible_description().as_deref(),
                Some("REASON"),
                "{label}"
            );
        }
    });
}

#[test]
fn the_compute_choices_of_a_job_name_the_coordinator() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        job.set_open(true);
        job.set_remote_configured(true);
        pump(0);
        for (label, hint) in [
            ("Remote Only", "Draw this job on the coordinator only."),
            (
                "Local + Remote",
                "Share this job between this computer and the coordinator.",
            ),
        ] {
            let pill = find(&ui, AccessibleRole::RadioButton, label);
            assert_eq!(
                pill.accessible_description().as_deref(),
                Some(hint),
                "{label}"
            );
        }
    });
}

#[test]
fn the_step_field_of_edit_render_job_follows_chips_and_a_reload() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        ui.global::<TiltVideoExportModel>()
            .on_step_value(|text| text.replace(',', ".").parse::<f32>().unwrap_or(0.0));
        let edits = Calls::<()>::default();
        let sink = edits.sink();
        job.on_edited(move || sink(()));

        job.set_open(true);
        job.set_is_video(true);
        job.set_step_text("1".into());
        pump(0);
        let field = || {
            find(
                &ui,
                AccessibleRole::TextInput,
                "Step Between Frames in Degrees",
            )
        };
        click(&field());
        keys(&ui, "Ctrl+A");
        type_text(&ui, "0.3");
        pump(0);
        assert_eq!(job.get_step_text(), "0.3");
        assert!(job.get_step_held());
        assert_ne!(edits.take(), [] as [(); 0]);

        click(&find(&ui, AccessibleRole::RadioButton, "0.5"));
        pump(600);
        assert_eq!(job.get_step_text(), "0.5");
        assert_eq!(field().accessible_value().as_deref(), Some("0.5"));
        let chip = find(&ui, AccessibleRole::RadioButton, "0.5");
        assert_eq!(chip.accessible_checked(), Some(true));
        assert_ne!(edits.take(), [] as [(); 0]);

        // What "Load the Job Again" does.
        job.set_step_text("0.25".into());
        pump(0);
        assert_eq!(field().accessible_value().as_deref(), Some("0.25"));
        let chip = find(&ui, AccessibleRole::RadioButton, "0.25");
        assert_eq!(chip.accessible_checked(), Some(true));
    });
}

#[test]
fn the_save_buttons_say_that_the_step_is_not_finished() {
    const UNFINISHED: &str = "Finish typing the step first: 0.01 to 5 degrees.";
    const LONG_RUN: &str =
        "This is a long run. Press once to confirm the number of frames for this action";
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        job.set_open(true);
        let says = |label: &str| {
            find(&ui, AccessibleRole::Button, label)
                .accessible_description()
                .unwrap_or_default()
                .to_string()
        };
        let read = |can: bool, unfinished: bool, long: bool| {
            job.set_can_save(can);
            job.set_can_save_as_new(can);
            job.set_step_unfinished(unfinished);
            job.set_save_needs_confirmation(long);
            job.set_save_as_new_needs_confirmation(long);
            pump(0);
            (says("Save Changes"), says("Save as New Job"))
        };
        assert_eq!(
            read(false, true, false),
            (UNFINISHED.to_owned(), UNFINISHED.to_owned())
        );
        assert_eq!(
            read(false, false, false),
            (
                "Nothing to save right now.".to_owned(),
                "These settings cannot be queued yet: see the note above.".to_owned()
            )
        );
        assert_eq!(
            read(true, false, false),
            (
                "Write these changes to the job.".to_owned(),
                "Keep this job as it is and queue these settings as a new job.".to_owned()
            )
        );
        let (save, as_new) = read(true, false, true);
        assert!(save.starts_with(LONG_RUN), "{save}");
        assert!(as_new.starts_with(LONG_RUN), "{as_new}");
    });
}

#[test]
fn the_fire_box_follows_a_reloaded_job() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        let edits = Calls::<bool>::default();
        let (sink, weak) = (edits.sink(), ui.as_weak());
        job.on_edited(move || {
            if let Some(ui) = weak.upgrade() {
                sink(ui.global::<JobEditModel>().get_ray_fire());
            }
        });
        job.set_open(true);
        job.set_is_ray(true);
        job.set_ray_fire(false);
        pump(0);
        let fire = || find(&ui, AccessibleRole::Checkbox, "Fire");

        click(&fire());
        pump(600);
        assert!(job.get_ray_fire());
        assert_eq!(edits.take(), [true]);

        // What "Load the Job Again" does.
        job.set_ray_fire(false);
        pump(0);
        assert_eq!(fire().accessible_checked(), Some(false));

        click(&fire());
        pump(0);
        assert!(job.get_ray_fire());
        assert_eq!(edits.take(), [true]);

        job.set_is_ray(false);
        pump(0);
        assert!(!exists(&ui, "Fire"));
    });
}

/// The dialog on a Path-Traced still at `step`; `own`: the job's own count is off the slider.
/// Answers `edited` as Rust does: a pick ends `samples_from_job`.
fn samples_unit(step: i32, own: bool) -> (JobEditDialogUnit, Calls<i32>) {
    let ui = JobEditDialogUnit::new().expect("the unit is built");
    let edits = Calls::default();
    let (note, weak) = (edits.sink(), ui.as_weak());
    let job = ui.global::<JobEditModel>();
    job.on_edited(move || {
        if let Some(ui) = weak.upgrade() {
            let job = ui.global::<JobEditModel>();
            job.set_samples_from_job(own && !job.get_samples_picked());
            note(job.get_sample_exponent());
        }
    });
    job.set_open(true);
    job.set_sample_exponent(step);
    job.set_samples_from_job(own);
    pump(0);
    (ui, edits)
}

/// The center of the samples slider and the width of one of its steps (from 3 to 15, so the
/// center is step 9).
fn slider(ui: &JobEditDialogUnit) -> (LogicalPosition, f32) {
    let element = find(ui, AccessibleRole::Slider, "Samples per Pixel");
    let (at, size) = (element.absolute_position(), element.size());
    let center = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    (center, (size.width - 14.0) / 12.0)
}

fn pointer_down(ui: &JobEditDialogUnit, position: LogicalPosition) {
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
}

fn pointer_up(ui: &JobEditDialogUnit, position: LogicalPosition) {
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
}

/// Moves the pressed pointer `steps` slider steps to the right of `from`.
fn drag(ui: &JobEditDialogUnit, from: LogicalPosition, one_step: f32, steps: f32) {
    let position = LogicalPosition::new(steps.mul_add(one_step, from.x), from.y);
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
}

#[test]
fn a_drag_reports_only_a_new_step() {
    on_ui_thread(|| {
        let (ui, edits) = samples_unit(9, false);
        let (center, one) = slider(&ui);
        let job = ui.global::<JobEditModel>();
        pointer_down(&ui, center);
        drag(&ui, center, one, 0.2);
        drag(&ui, center, one, 0.4);
        assert_eq!(edits.take(), [] as [i32; 0]);
        assert_eq!(job.get_sample_exponent(), 9);
        drag(&ui, center, one, 1.0);
        drag(&ui, center, one, 1.2);
        assert_eq!(edits.take(), [10]);
        pointer_up(&ui, LogicalPosition::new(1.2_f32.mul_add(one, center.x), center.y));
        assert_eq!(edits.take(), [] as [i32; 0]);

        // A press on the rail, four steps from the thumb.
        let (ui, edits) = samples_unit(5, false);
        let (center, _) = slider(&ui);
        pointer_down(&ui, center);
        pointer_up(&ui, center);
        assert_eq!(edits.take(), [9]);
    });
}

#[test]
fn a_press_on_the_shown_step_replaces_a_count_of_its_own() {
    on_ui_thread(|| {
        let (ui, edits) = samples_unit(9, true);
        let (center, _) = slider(&ui);
        let job = ui.global::<JobEditModel>();
        pointer_down(&ui, center);
        pointer_up(&ui, center);
        assert_eq!(edits.take(), [9]);
        assert!(job.get_samples_picked());
        assert!(!job.get_samples_from_job());
        pump(600);
        pointer_down(&ui, center);
        pointer_up(&ui, center);
        assert_eq!(edits.take(), [] as [i32; 0]);

        let (ui, edits) = samples_unit(9, false);
        let (center, _) = slider(&ui);
        pointer_down(&ui, center);
        pointer_up(&ui, center);
        assert_eq!(edits.take(), [] as [i32; 0]);
        assert!(!ui.global::<JobEditModel>().get_samples_picked());
    });
}

#[test]
fn a_cancelled_drag_puts_step_and_pick_back() {
    on_ui_thread(|| {
        let (ui, edits) = samples_unit(9, false);
        let (center, one) = slider(&ui);
        let job = ui.global::<JobEditModel>();
        pointer_down(&ui, center);
        drag(&ui, center, one, 1.0);
        ui.window().dispatch_event(WindowEvent::PointerExited);
        pump(0);
        assert_eq!(job.get_sample_exponent(), 9);
        assert_eq!(edits.take(), [10, 9]);
        assert!(!job.get_samples_picked());

        let (ui, _edits) = samples_unit(9, true);
        let (center, _) = slider(&ui);
        let job = ui.global::<JobEditModel>();
        pointer_down(&ui, center);
        ui.window().dispatch_event(WindowEvent::PointerExited);
        pump(0);
        assert_eq!(job.get_sample_exponent(), 9);
        assert!(!job.get_samples_picked());
        assert!(job.get_samples_from_job());
    });
}

#[test]
fn the_samples_slider_takes_the_keys_of_every_slider() {
    on_ui_thread(|| {
        let (ui, edits) = samples_unit(9, false);
        let (center, _) = slider(&ui);
        pointer_down(&ui, center);
        pointer_up(&ui, center);
        for chord in ["Right", "Left", "End", "End", "Home"] {
            keys(&ui, chord);
        }
        assert_eq!(edits.take(), [10, 9, 15, 3]);

        let (ui, edits) = samples_unit(9, true);
        for _ in 0..200 {
            if holds_focus(&ui, "ValueSlider::keys") {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(holds_focus(&ui, "ValueSlider::keys"));
        keys(&ui, "Right");
        keys(&ui, "Left");
        assert_eq!(edits.take(), [10, 9]);
        assert!(ui.global::<JobEditModel>().get_samples_picked());
    });
}

#[test]
fn a_count_of_the_jobs_own_is_said_once() {
    const SAMPLES_NOTE: &str = "The job has 100 samples per pixel, which is no step of the slider. It keeps them until you move the slider.";
    const BOUNCES_NOTE: &str = "The job stops after 10 bounces, which is not on this row. It keeps them until you pick another.";
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        job.set_open(true);
        job.set_sample_exponent(10);
        let count = |text: &str| ElementHandle::find_by_accessible_label(&ui, text).count();

        job.set_samples_from_job(true);
        job.set_job_samples(100);
        job.set_bounces_from_job(true);
        job.set_job_bounces(10);
        pump(0);
        for text in ["from job", "100", SAMPLES_NOTE, BOUNCES_NOTE] {
            assert_eq!(count(text), 1, "{text}");
        }
        assert_eq!(count("1024"), 0);

        job.set_samples_from_job(false);
        job.set_bounces_from_job(false);
        pump(0);
        assert_eq!(count("1024"), 1);
        for text in ["from job", "100", SAMPLES_NOTE, BOUNCES_NOTE] {
            assert_eq!(count(text), 0, "{text}");
        }
    });
}

#[test]
fn the_job_editor_offers_the_published_ladder() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        ui.global::<SettingsModel>()
            .set_bounce_ladder(ModelRc::new(VecModel::from(vec![5, 9, 77])));
        let model = ui.global::<JobEditModel>();
        let edited = Calls::<()>::default();
        let sink = edited.sink();
        model.on_edited(move || sink(()));
        model.set_open(true);

        // A job whose cap is on the ladder.
        model.set_bounces_from_job(false);
        model.set_bounce_index(0);
        pump(0);
        for cap in ["5", "9", "77"] {
            let _ = find(&ui, AccessibleRole::RadioButton, cap);
        }
        assert!(!exists(&ui, "128"));
        click(&find(&ui, AccessibleRole::RadioButton, "77"));
        assert_eq!(model.get_bounce_index(), 2);
        assert!(!model.get_bounces_picked());
        assert_eq!(edited.take().len(), 1);

        // A job with a cap of its own: nothing is selected until one is picked.
        model.set_bounces_from_job(true);
        model.set_job_bounces(50);
        model.set_bounces_picked(false);
        model.set_bounce_index(0);
        pump(600);
        let five = find(&ui, AccessibleRole::RadioButton, "5");
        assert_eq!(five.accessible_checked(), Some(false));
        click(&find(&ui, AccessibleRole::RadioButton, "9"));
        assert!(model.get_bounces_picked());
        assert_eq!(model.get_bounce_index(), 1);
        assert_eq!(edited.take().len(), 1);
    });
}

/// The section captions of the dialog that are drawn, from the top down.
fn drawn_captions(ui: &JobEditDialogUnit) -> Vec<&'static str> {
    const CAPTIONS: [&str; 12] = [
        "Material",
        "Output Location",
        "Output Size",
        "Axes",
        "Angle Range & Step",
        "Overlay",
        "Compute",
        "Anti-Aliasing",
        "Sample Count (Higher = Slower, Smoother)",
        "Max Ray Bounces",
        "Color Space",
        "Frame Rate",
    ];
    let mut drawn: Vec<(f32, &'static str)> = CAPTIONS
        .into_iter()
        .filter_map(|caption| {
            ElementHandle::find_by_accessible_label(ui, caption)
                .find(|element| element.accessible_role() == Some(AccessibleRole::Text))
                .map(|element| (element.absolute_position().y, caption))
        })
        .collect();
    drawn.sort_by(|first, second| first.0.total_cmp(&second.0));
    drawn.into_iter().map(|(_, caption)| caption).collect()
}

#[test]
fn the_dialog_shows_the_sections_of_its_job_in_their_order() {
    const TOP: [&str; 3] = ["Material", "Output Location", "Output Size"];
    const SWEEP: [&str; 3] = ["Axes", "Angle Range & Step", "Overlay"];
    const SAMPLES: &str = "Sample Count (Higher = Slower, Smoother)";
    const END: [&str; 2] = ["Max Ray Bounces", "Color Space"];
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        job.set_open(true);
        let shown = |is_video: bool, is_ray: bool| {
            job.set_is_video(is_video);
            job.set_is_ray(is_ray);
            pump(0);
            drawn_captions(&ui)
        };

        let still = [&TOP[..], &["Compute", SAMPLES], &END].concat();
        assert_eq!(shown(false, false), still);
        let ray = [&TOP[..], &["Compute", "Anti-Aliasing"], &END].concat();
        assert_eq!(shown(false, true), ray);
        let video = [&TOP[..], &SWEEP, &["Compute", SAMPLES], &END, &["Frame Rate"]].concat();
        assert_eq!(shown(true, false), video);
    });
}

#[test]
fn an_axis_pill_changes_its_own_axis() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        let edits = Calls::<()>::default();
        let sink = edits.sink();
        job.on_edited(move || sink(()));
        job.set_open(true);
        job.set_is_video(true);
        job.set_axis_0(true);
        job.set_axis_1(false);
        job.set_axis_2(false);
        job.set_axis_3(false);
        pump(0);
        let axes = || {
            [
                job.get_axis_0(),
                job.get_axis_1(),
                job.get_axis_2(),
                job.get_axis_3(),
            ]
        };
        let start = [true, false, false, false];
        let pills = [
            "0\u{b0} (length)",
            "45\u{b0}",
            "90\u{b0} (width)",
            "135\u{b0}",
        ];
        for (index, label) in pills.into_iter().enumerate() {
            let mut changed = start;
            changed[index] = !changed[index];
            click(&find(&ui, AccessibleRole::Button, label));
            pump(600);
            assert_eq!(axes(), changed, "{label}");
            assert_eq!(edits.take().len(), 1, "{label}");
            click(&find(&ui, AccessibleRole::Button, label));
            pump(600);
            assert_eq!(axes(), start, "{label}");
            assert_eq!(edits.take().len(), 1, "{label}");
        }
    });
}

/// One unticked row of the Copy to Materials checklist.
fn choice(name: &str) -> JobCopyChoice {
    JobCopyChoice {
        name: name.into(),
        ticked: false,
    }
}

/// The open Copy to Materials dialog of a Quartz job over three unticked materials.
fn copy_unit() -> (CopyMaterialsDialogUnit, Rc<VecModel<JobCopyChoice>>) {
    let ui = CopyMaterialsDialogUnit::new().expect("the unit is built");
    let rows = Rc::new(VecModel::from(vec![
        choice("Quartz"),
        choice("Ruby"),
        choice("Sapphire"),
    ]));
    let copy = ui.global::<JobCopyModel>();
    copy.set_choices(ModelRc::from(Rc::clone(&rows)));
    copy.set_source_material("Quartz".into());
    copy.set_open(true);
    (ui, rows)
}

#[test]
fn ticking_a_material_keeps_the_row_and_the_keyboard() {
    on_ui_thread(|| {
        let (ui, rows) = copy_unit();
        let copy = ui.global::<JobCopyModel>();
        let toggled = Calls::<String>::default();
        let (note, held) = (toggled.sink(), Rc::clone(&rows));
        copy.on_toggle(move |name| {
            note(name.to_string());
            for index in 0..held.row_count() {
                if let Some(mut row) = held.row_data(index)
                    && row.name == name
                {
                    row.ticked = !row.ticked;
                    held.set_row_data(index, row);
                }
            }
        });
        let cancels = Calls::<()>::default();
        let cancelled = cancels.sink();
        copy.on_cancel(move || cancelled(()));
        pump(0);

        click(&find(&ui, AccessibleRole::Checkbox, "Ruby"));
        pump(600);
        keys(&ui, "Space");
        keys(&ui, "Space");
        assert_eq!(toggled.take(), ["Ruby", "Ruby", "Ruby"]);
        let ruby = find(&ui, AccessibleRole::Checkbox, "Ruby");
        assert_eq!(ruby.accessible_checked(), Some(true));

        keys(&ui, "Tab");
        keys(&ui, "Space");
        assert_eq!(toggled.take(), ["Sapphire"]);

        keys(&ui, "Escape");
        assert_eq!(cancels.take().len(), 1);
    });
}

#[test]
fn the_list_says_when_it_is_empty() {
    const NO_MATCH: &str = "No material matches \"xyz\".";
    const NO_MATERIAL: &str = "No materials are available.";
    on_ui_thread(|| {
        let ui = CopyMaterialsDialogUnit::new().expect("the unit is built");
        let copy = ui.global::<JobCopyModel>();
        copy.set_open(true);
        copy.set_materials(ModelRc::new(VecModel::from(vec![SharedString::from(
            "Quartz",
        )])));
        copy.set_query("xyz".into());
        pump(0);
        assert!(exists(&ui, NO_MATCH));

        copy.set_materials(ModelRc::default());
        pump(0);
        assert!(exists(&ui, NO_MATERIAL));

        copy.set_choices(ModelRc::new(VecModel::from(vec![choice("Quartz")])));
        pump(0);
        assert!(!exists(&ui, NO_MATCH));
        assert!(!exists(&ui, NO_MATERIAL));
    });
}

#[test]
fn the_heading_counts_the_ticked_materials() {
    on_ui_thread(|| {
        let (ui, _rows) = copy_unit();
        let copy = ui.global::<JobCopyModel>();
        for (picked, heading) in [
            (&[][..], "Tick a material to copy this job to it."),
            (&["Ruby"][..], "1 new job, queued after this one"),
            (
                &["Ruby", "Sapphire"][..],
                "2 new jobs, queued after this one",
            ),
        ] {
            let names: Vec<SharedString> = picked.iter().map(|&name| name.into()).collect();
            copy.set_picked(ModelRc::new(VecModel::from(names)));
            pump(0);
            assert!(exists(&ui, heading), "{picked:?}");
        }
    });
}

