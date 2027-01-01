//! The step field and the step chips of a tilt video, and the section that counts its frames.

mod descriptions;

use pleochroma::cast::f64_to_i32;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, HiddenTiltVideoValues, PreferencesModel,
    RemoteAvailabilityItem, RemoteWorkerModel, RenderJobsModel, SettingsModel, TiltModel,
    TiltPosePreview, TiltStepUnit, TiltVideoExportModel, TiltVideoExportSectionUnit, TransferWords,
    click, exists, find, find_id, keys, on_ui_thread, pump, type_text,
};
use slint::ComponentHandle;

const NO_STEP: &str = "The tilt step must be between 0.01 and 5 degrees.";
const UNKNOWN_FRAMES: &str = "Frames: not known until the step can be read.";

/// The step a text means to the stand-in: a number with a point from 0.01 to 5.
fn stand_in_step(text: &str) -> Option<f64> {
    text.parse::<f64>()
        .ok()
        .filter(|step| (0.01..=5.0).contains(step))
}

/// The section with a stand-in answering its pure callbacks.
fn section() -> TiltVideoExportSectionUnit {
    let ui = TiltVideoExportSectionUnit::new().expect("the unit is built");
    let model = ui.global::<TiltVideoExportModel>();
    model.on_step_problem(|text| {
        stand_in_step(&text).map_or_else(|| NO_STEP.into(), |_| slint::SharedString::new())
    });
    let count = |text: &str| {
        stand_in_step(text).map_or(0, |step| f64_to_i32((180.0 / step).round()) + 1)
    };
    model.on_frame_count(move |_, _, text, _| count(&text));
    model.on_rendered_frame_count(move |_, _, text, _| count(&text));
    model.on_step_value(|text| {
        stand_in_step(&text).map_or(0.0, pleochroma::cast::f64_to_f32)
    });
    model.on_custom_resolution_index(|| 12);
    model.on_preview_video_folder_name(|_, _, _, _| "name".into());
    model.on_asks_first(|frames| frames > 2000);
    let weak = ui.as_weak();
    model.on_run_key(move |_| {
        weak.upgrade().map_or_default(|ui| {
            let model = ui.global::<TiltVideoExportModel>();
            format!(
                "{}/{}",
                model.get_step_text(),
                model.get_sample_exponent_raw()
            )
            .into()
        })
    });
    ui
}

/// Sets up the coordinator of the section.
fn set_coordinator(ui: &TiltVideoExportSectionUnit, configured: bool) {
    ui.global::<RemoteWorkerModel>()
        .set_availability(RemoteAvailabilityItem {
            configured,
            reachable_render_capable: configured,
        });
}

/// The presses of the two buttons that start a video, as the model got them.
fn presses(ui: &TiltVideoExportSectionUnit) -> (Calls<i32>, Calls<i32>) {
    let started = Calls::<i32>::default();
    ui.global::<TiltVideoExportModel>()
        .on_start_video_export(started.sink());
    let added = Calls::<i32>::default();
    ui.global::<RenderJobsModel>()
        .on_add_tilt_video_job(added.sink());
    (started, added)
}

/// Whether the banner of a long run says anything.
fn banner_is_there(ui: &TiltVideoExportSectionUnit) -> bool {
    find_id(ui, "TiltVideoExportSectionUnit::section")
        .query_descendants()
        .match_predicate(|element| {
            element.accessible_label().is_some_and(|label| {
                label.starts_with("This is a long run") || label.starts_with("Confirmed for")
            })
        })
        .find_first()
        .is_some()
}

#[test]
fn a_confirmation_ends_with_any_change_and_belongs_to_one_button() {
    on_ui_thread(|| {
        let ui = section();
        let model = ui.global::<TiltVideoExportModel>();
        let (started, added) = presses(&ui);
        model.set_step_text("0.05".into());
        pump(0);
        let button = |label: &str| find(&ui, AccessibleRole::Button, label);
        let press = |label: &str| {
            pump(600);
            click(&button(label));
            pump(0);
        };
        let review = "Review 3601 Frames";
        let start = "Start Video Export";

        press(review);
        assert_eq!(started.take(), [] as [i32; 0]);
        assert!(exists(&ui, start));

        press(start);
        assert_eq!(started.take(), [0]);
        assert!(exists(&ui, review));

        press(review);
        press("Add to Queue");
        assert_eq!(added.take(), [] as [i32; 0]);

        press("Add to Queue");
        assert_eq!(added.take(), [0]);

        press(review);
        model.set_sample_exponent_raw(12.0);
        pump(0);
        assert!(exists(&ui, review));
        assert_eq!(started.take(), [] as [i32; 0]);

        press(review);
        model.set_step_text("0.06".into());
        pump(0);
        assert!(exists(&ui, "Review 3001 Frames"));

        model.set_step_text("1".into());
        pump(0);
        press(start);
        press("Add to Queue");
        assert_eq!(started.take(), [0]);
        assert_eq!(added.take(), [0]);
        assert!(!banner_is_there(&ui));
    });
}

#[test]
fn the_notice_names_the_button_on_screen() {
    on_ui_thread(|| {
        let ui = section();
        let model = ui.global::<TiltVideoExportModel>();
        let _presses = presses(&ui);
        model.set_step_text("0.05".into());
        pump(0);
        let press = |label: &str| {
            pump(600);
            click(&find(&ui, AccessibleRole::Button, label));
            pump(0);
        };

        assert!(exists(
            &ui,
            "This is a long run: 3601 frames (3601 rendered). Press Review 3601 Frames to \
             confirm a start, or Add to Queue to confirm a job, then press the same button again."
        ));
        press("Review 3601 Frames");
        assert!(exists(
            &ui,
            "Confirmed for 3601 frames: press Start Video Export again to render this video now."
        ));
        press("Add to Queue");
        assert!(exists(
            &ui,
            "Confirmed for 3601 frames: press Add to Queue again to save this video as a job."
        ));
    });
}

#[test]
fn the_simple_section_says_what_it_hides() {
    on_ui_thread(|| {
        let note = "Some advanced settings are in use. Switch to Advanced to see them.";
        for (simple, answer, shown) in [
            (true, false, false),
            (true, true, true),
            (false, true, false),
        ] {
            let ui = section();
            ui.global::<TiltVideoExportModel>()
                .on_advanced_in_use(move |_| answer);
            ui.global::<PreferencesModel>().set_simple_mode(simple);
            pump(0);
            assert_eq!(exists(&ui, note), shown, "{simple} {answer}");
        }
        for (configured, compute, uses) in [
            (true, 0, false),
            (true, 1, true),
            (true, 2, true),
            (false, 2, false),
        ] {
            let ui = section();
            let model = ui.global::<TiltVideoExportModel>();
            let held = Calls::<HiddenTiltVideoValues>::default();
            let sink = held.sink();
            model.on_advanced_in_use(move |values| {
                sink(values);
                false
            });
            ui.global::<PreferencesModel>().set_simple_mode(true);
            set_coordinator(&ui, configured);
            model.set_compute_target_index(compute);
            pump(0);
            assert!(!exists(&ui, note));
            let last = held.take().pop().map(|values| values.uses_coordinator);
            assert_eq!(last, Some(uses), "{configured} {compute}");
        }
    });
}

#[test]
fn the_transfer_texts_of_the_video_come_from_the_shared_rule() {
    on_ui_thread(|| {
        let ui = section();
        let model = ui.global::<TiltVideoExportModel>();
        let asked = Calls::<(i32, bool, bool)>::default();
        let sink = asked.sink();
        ui.global::<RemoteWorkerModel>()
            .on_transfer_words(move |compute, share, video| {
                sink((compute, share, video));
                TransferWords {
                    full_data: "A".into(),
                    final_picture: "B".into(),
                    full_data_note: "C note".into(),
                    final_picture_note: "D note".into(),
                }
            });
        set_coordinator(&ui, true);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let mut last = None;
        for (compute, share, transfer, note) in [
            (2, true, 0, "C note"),
            (2, true, 1, "D note"),
            (1, false, 1, "D note"),
        ] {
            model.set_compute_target_index(compute);
            ui.global::<SettingsModel>()
                .set_contribute_to_final_picture(share);
            model.set_transfer_index(transfer);
            pump(0);
            assert!(exists(&ui, note), "{compute} {share} {transfer}");
            last = asked.take().pop().or(last);
            assert_eq!(last, Some((compute, share, true)));
        }
        for (pill, said) in [("Full Data", "A"), ("Final Picture Only", "B")] {
            let description = find(&ui, AccessibleRole::RadioButton, pill).accessible_description();
            assert_eq!(description.as_deref(), Some(said), "{pill}");
        }
    });
}

#[test]
fn the_transfer_is_offered_only_where_it_does_something() {
    on_ui_thread(|| {
        for (configured, compute, simple, offered) in [
            (true, 2, false, true),
            (true, 0, false, false),
            (false, 2, false, false),
            (true, 2, true, false),
        ] {
            let ui = section();
            ui.global::<RemoteWorkerModel>()
                .on_transfer_words(|_, _, _| TransferWords {
                    full_data_note: "C note".into(),
                    ..TransferWords::default()
                });
            set_coordinator(&ui, configured);
            ui.global::<TiltVideoExportModel>()
                .set_compute_target_index(compute);
            ui.global::<PreferencesModel>().set_simple_mode(simple);
            pump(0);
            let row = format!("{configured} {compute} {simple}");
            assert_eq!(exists(&ui, "Full Data"), offered, "{row}");
            assert_eq!(exists(&ui, "C note"), offered, "{row}");
        }
    });
}

/// Every control of the section that changes the video, by role and label.
const LOCKED: [(AccessibleRole, &str); 34] = [
    (AccessibleRole::Button, "0\u{b0} (length)"),
    (AccessibleRole::Button, "45\u{b0}"),
    (AccessibleRole::Button, "90\u{b0} (width)"),
    (AccessibleRole::Button, "135\u{b0}"),
    (AccessibleRole::Button, "Brilliance"),
    (AccessibleRole::Button, "Windowing"),
    (AccessibleRole::Button, "Extinction"),
    (AccessibleRole::Button, "Tilt Brilliance"),
    (AccessibleRole::Button, "Angle"),
    (AccessibleRole::Button, "Change..."),
    (
        AccessibleRole::Checkbox,
        "Include Optical Diagnostics (4 Samples/Pixel)",
    ),
    (AccessibleRole::Checkbox, "Turn Stone 90\u{b0}"),
    (AccessibleRole::Checkbox, "Stone Shadow"),
    (AccessibleRole::Checkbox, "Tray Reflection"),
    (AccessibleRole::Checkbox, "Show Performance Values"),
    (AccessibleRole::Checkbox, "Keep PNG Frames After Muxing"),
    (AccessibleRole::Spinbox, "Start Angle in Degrees"),
    (AccessibleRole::Spinbox, "End Angle in Degrees"),
    (AccessibleRole::Spinbox, "Video Width in Pixels"),
    (AccessibleRole::Spinbox, "Video Height in Pixels"),
    (AccessibleRole::TextInput, "Step Between Frames in Degrees"),
    (AccessibleRole::TextInput, "Video Folder Name Template"),
    (AccessibleRole::Combobox, "Video Resolution"),
    (AccessibleRole::Slider, "Samples per Pixel, as a Power of Two"),
    (AccessibleRole::RadioButton, "0.5"),
    (AccessibleRole::RadioButton, "30 fps"),
    (AccessibleRole::RadioButton, "Path-Traced"),
    (AccessibleRole::RadioButton, "Ray-Traced"),
    (AccessibleRole::RadioButton, "12"),
    (AccessibleRole::RadioButton, "Rec.2020"),
    (AccessibleRole::RadioButton, "Remote Only"),
    (AccessibleRole::RadioButton, "Local + Remote"),
    (AccessibleRole::RadioButton, "Full Data"),
    (AccessibleRole::RadioButton, "Final Picture Only"),
];

/// The section in the Advanced interface with every control on screen.
fn full_section() -> TiltVideoExportSectionUnit {
    let ui = section();
    let model = ui.global::<TiltVideoExportModel>();
    ui.global::<PreferencesModel>().set_simple_mode(false);
    set_coordinator(&ui, true);
    model.set_compute_target_index(2);
    model.set_show_values(true);
    model.set_resolution_preset(12);
    pump(0);
    ui
}

#[test]
fn no_setting_of_a_running_video_can_be_changed() {
    on_ui_thread(|| {
        let ui = full_section();
        let model = ui.global::<TiltVideoExportModel>();
        let enabled = |running: bool| {
            model.set_is_exporting(running);
            pump(0);
            for (role, label) in LOCKED {
                let found = find(&ui, role, label).accessible_enabled();
                assert_eq!(found, Some(!running), "{label}");
            }
        };
        enabled(true);
        for label in ["Rec.2020", "Ray-Traced"] {
            pump(600);
            click(&find(&ui, AccessibleRole::RadioButton, label));
        }
        assert_eq!(model.get_selected_color_space_index(), 0);
        assert_eq!(model.get_engine_index(), 0);
        for label in ["Rec.2020", "Full Data", "0.5", "Path-Traced"] {
            let said = find(&ui, AccessibleRole::RadioButton, label).accessible_description();
            assert_eq!(
                said.as_deref(),
                Some("Wait for the video to finish or cancel it."),
                "{label}"
            );
        }
        enabled(false);
    });
}

#[test]
fn the_diagnostics_box_says_which_of_its_two_locks_holds() {
    on_ui_thread(|| {
        let ui = full_section();
        let model = ui.global::<TiltVideoExportModel>();
        let hint = "Adds the optical diagnostics and a model caption to every frame of the video.";
        let renderer = "Only a Path-Traced video can carry the diagnostics.";
        let running = "Wait for the video to finish or cancel it.";
        for (exporting, engine, enabled, said) in [
            (false, 0, true, hint),
            (false, 1, false, renderer),
            (true, 0, false, running),
            (true, 1, false, running),
        ] {
            model.set_is_exporting(exporting);
            model.set_engine_index(engine);
            pump(0);
            let check_box = find(
                &ui,
                AccessibleRole::Checkbox,
                "Include Optical Diagnostics (4 Samples/Pixel)",
            );
            assert_eq!(check_box.accessible_enabled(), Some(enabled), "{exporting} {engine}");
            assert_eq!(
                check_box.accessible_description().as_deref(),
                Some(said),
                "{exporting} {engine}"
            );
        }
    });
}

#[test]
fn cancel_and_run_in_background_stay_usable() {
    on_ui_thread(|| {
        let ui = section();
        let model = ui.global::<TiltVideoExportModel>();
        let cancelled = Calls::<()>::default();
        let sink = cancelled.sink();
        model.on_cancel_video_export(move || sink(()));
        let tilt = ui.global::<TiltModel>();
        tilt.set_dialog_open(true);
        model.set_is_exporting(true);
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        click(&find(&ui, AccessibleRole::Button, "Run in Background"));
        pump(0);
        assert_eq!(cancelled.take().len(), 1);
        assert!(!tilt.get_dialog_open());

        model.set_is_exporting(false);
        pump(0);
        assert!(!exists(&ui, "Cancel"));
        assert!(!exists(&ui, "Run in Background"));
        assert!(exists(&ui, "Add to Queue"));
        assert!(exists(&ui, "Start Video Export"));
    });
}

/// The step field of the window `ui`.
fn step_field<C: ComponentHandle>(ui: &C) -> ElementHandle {
    find(
        ui,
        AccessibleRole::TextInput,
        "Step Between Frames in Degrees",
    )
}

/// The step chip of the window `ui` with this label.
fn step_chip<C: ComponentHandle>(ui: &C, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::RadioButton, label)
}

/// The labels of the step chips that are checked.
fn checked_chips<C: ComponentHandle>(ui: &C) -> Vec<&'static str> {
    ["0.05", "0.1", "0.25", "0.5", "1"]
        .into_iter()
        .filter(|label| step_chip(ui, label).accessible_checked() == Some(true))
        .collect()
}

#[test]
fn a_step_chip_replaces_the_typed_text_for_good() {
    on_ui_thread(|| {
        let ui = section();
        let model = ui.global::<TiltVideoExportModel>();
        let type_step = |text: &str| {
            click(&step_field(&ui));
            keys(&ui, "Ctrl+A");
            type_text(&ui, text);
            pump(600);
        };
        let shows = |step: &str| {
            assert_eq!(step_field(&ui).accessible_value().as_deref(), Some(step));
            assert_eq!(model.get_step_text(), step);
            assert_eq!(checked_chips(&ui), [step]);
        };
        pump(0);

        type_step("0.05");
        click(&step_chip(&ui, "0.5"));
        pump(600);
        shows("0.5");

        click(&find(
            &ui,
            AccessibleRole::Spinbox,
            "Start Angle in Degrees",
        ));
        pump(0);
        shows("0.5");

        type_step("0.05");
        click(&step_chip(&ui, "0.05"));
        pump(0);
        shows("0.05");
    });
}

#[test]
fn the_field_follows_a_step_that_rust_sets() {
    on_ui_thread(|| {
        let ui = section();
        let model = ui.global::<TiltVideoExportModel>();
        pump(0);

        click(&step_field(&ui));
        keys(&ui, "Ctrl+A");
        type_text(&ui, "0.3");
        pump(0);
        assert_eq!(model.get_step_text(), "0.3");

        model.set_step_text("2".into());
        pump(0);
        assert_eq!(step_field(&ui).accessible_value().as_deref(), Some("2"));
        assert_eq!(checked_chips(&ui), [] as [&str; 0]);
    });
}

#[test]
fn the_frame_line_follows_the_text_and_the_red_sentence_waits_for_the_field() {
    on_ui_thread(|| {
        let ui = section();
        let model = ui.global::<TiltVideoExportModel>();
        let field = || step_field(&ui);
        let line = || {
            find_id(&ui, "TiltVideoExportSection::frames_line")
                .accessible_label()
                .expect("the line has a text")
        };
        pump(0);

        click(&field());
        keys(&ui, "Ctrl+A");
        type_text(&ui, "0");
        pump(0);
        assert_eq!(model.get_step_text(), "0");
        assert_eq!(line(), UNKNOWN_FRAMES);
        assert!(!exists(&ui, NO_STEP));

        type_text(&ui, ".25");
        pump(0);
        assert!(line().starts_with("Frames: 721"), "{}", line());

        keys(&ui, "Ctrl+A");
        type_text(&ui, "abc");
        pump(0);
        assert_eq!(model.get_step_text(), "abc");
        assert_eq!(line(), UNKNOWN_FRAMES);
        assert!(!exists(&ui, NO_STEP));

        click(&find(
            &ui,
            AccessibleRole::Spinbox,
            "Start Angle in Degrees",
        ));
        pump(0);
        assert!(exists(&ui, NO_STEP));
        assert_eq!(field().accessible_value().as_deref(), Some("abc"));

        model.set_step_held(true);
        ui.set_expanded(false);
        pump(0);
        ui.set_expanded(true);
        pump(0);
        assert!(!model.get_step_held());
        assert!(exists(&ui, NO_STEP));
    });
}

/// The bar is named for its stage, and a run that ended shows neither.
#[test]
fn the_section_says_that_it_encodes() {
    on_ui_thread(|| {
        let ui = section();
        let model = ui.global::<TiltVideoExportModel>();
        model.set_is_exporting(true);
        model.set_current_frame(181);
        model.set_total_frames(181);
        model.set_progress(0.4);
        let bar = |name: &str| find(&ui, AccessibleRole::ProgressIndicator, name);

        model.set_encoding(false);
        pump(0);
        assert!(exists(&ui, "Frame 181 / 181"));
        assert!(exists(&ui, "40%"));
        assert!(exists(&ui, "Video Export Progress"));
        assert!(!exists(&ui, "Encoding the Video"));
        assert_eq!(
            bar("Video Export Progress")
                .accessible_value()
                .as_deref(),
            Some("40 percent")
        );

        model.set_encoding(true);
        pump(0);
        assert!(exists(&ui, "Encoding the Video"));
        assert!(exists(&ui, "40%"));
        assert!(!exists(&ui, "Frame 181 / 181"));
        assert!(!exists(&ui, "Video Export Progress"));
        assert_eq!(
            bar("Video Encoding Progress")
                .accessible_value()
                .as_deref(),
            Some("40 percent")
        );

        model.set_is_exporting(false);
        pump(0);
        for gone in [
            "Frame 181 / 181",
            "Encoding the Video",
            "40%",
            "Video Export Progress",
            "Video Encoding Progress",
        ] {
            assert!(!exists(&ui, gone), "{gone}");
        }
    });
}

#[test]
fn the_note_about_the_size_is_shown_only_when_there_is_one() {
    on_ui_thread(|| {
        let ui = section();
        let model = ui.global::<TiltVideoExportModel>();
        model.on_video_size_note(|preset, _, _| {
            if preset == 6 {
                "too large".into()
            } else {
                slint::SharedString::new()
            }
        });
        model.set_resolution_preset(6);
        pump(0);
        assert!(exists(&ui, "too large"));
        model.set_resolution_preset(8);
        pump(0);
        assert!(!exists(&ui, "too large"));
    });
}

/// The section asks what ffmpeg can make each time it is unfolded, and shows the answer above
/// the Start button.
#[test]
fn the_section_shows_the_note_of_the_encoder() {
    on_ui_thread(|| {
        let ui = section();
        let model = ui.global::<TiltVideoExportModel>();
        let asked = Calls::<()>::default();
        let sink = asked.sink();
        model.on_check_encoder(move || sink(()));
        let mut count = 0;
        for (open, total) in [(false, 0), (true, 1), (false, 1), (true, 2)] {
            ui.set_expanded(open);
            pump(0);
            count += asked.take().len();
            assert_eq!(count, total, "open {open}");
        }

        model.set_encoder_note("why".into());
        pump(0);
        let note = find(&ui, AccessibleRole::Text, "why").absolute_position();
        let start = find(&ui, AccessibleRole::Button, "Start Video Export").absolute_position();
        assert!(note.y < start.y, "{note:?} {start:?}");

        model.set_encoder_note(slint::SharedString::default());
        pump(0);
        assert!(!exists(&ui, "why"));
    });
}

/// A tall, a wide and a very narrow picture all fit the same square.
#[test]
fn a_tall_video_keeps_its_pictures_inside_the_square() {
    on_ui_thread(|| {
        let ui = section();
        let model = ui.global::<TiltVideoExportModel>();
        for ((width, height), shown) in [
            ((135, 240), (67.5, 120.0)),
            ((240, 135), (120.0, 67.5)),
            ((32, 120), (32.0, 120.0)),
        ] {
            let picture = || {
                slint::Image::from_rgba8(slint::SharedPixelBuffer::new(width, height))
            };
            let row = TiltPosePreview {
                axis_index: 0,
                start: picture(),
                end: picture(),
            };
            model.set_pose_previews(std::rc::Rc::new(slint::VecModel::from(vec![row])).into());
            pump(0);
            for end in ["start angle, -90", "end angle, 90"] {
                let label =
                    format!("The stone at the {end} degrees, about the 0° (length) axis");
                let size = find(&ui, AccessibleRole::Image, &label).size();
                assert!((size.width - shown.0).abs() <= 0.5, "{width}x{height}: {size:?}");
                assert!((size.height - shown.1).abs() <= 0.5, "{width}x{height}: {size:?}");
            }
        }
    });
}

/// Both texts about the computer that is not this one call it the coordinator.
#[test]
fn the_two_dialogs_show_the_one_name() {
    on_ui_thread(|| {
        let ui = section();
        pump(0);
        assert!(exists(
            &ui,
            "No coordinator is set up. This computer renders the video alone."
        ));

        ui.global::<RemoteWorkerModel>()
            .set_availability(RemoteAvailabilityItem {
                configured: true,
                reachable_render_capable: true,
            });
        ui.global::<TiltVideoExportModel>().set_compute_target_index(1);
        pump(0);
        assert!(exists(
            &ui,
            "Remote Only keeps this computer free: nothing is traced here, it only receives and \
             saves the frames. If the coordinator stops answering, the video stops with a \
             message instead of continuing here."
        ));
    });
}

#[test]
fn a_chip_replaces_a_typed_step_and_the_field_follows_the_model() {
    on_ui_thread(|| {
        let ui = TiltStepUnit::new().expect("the unit is built");
        ui.global::<TiltVideoExportModel>()
            .on_step_value(|text| text.replace(',', ".").parse::<f32>().unwrap_or(0.0));
        let edits = Calls::<()>::default();
        let sink = edits.sink();
        ui.on_edited(move || sink(()));
        let field = || step_field(&ui);
        let lit = || checked_chips(&ui);

        pump(0);
        assert_eq!(field().accessible_value().as_deref(), Some("1"));
        assert_eq!(lit(), ["1"]);

        click(&field());
        keys(&ui, "Ctrl+A");
        type_text(&ui, "0.3");
        pump(0);
        assert_eq!(ui.get_text(), "0.3");
        assert!(ui.get_held());
        assert_eq!(lit(), [] as [&str; 0]);
        assert_ne!(edits.take(), [] as [(); 0]);

        click(&step_chip(&ui, "0.5"));
        pump(600);
        assert_eq!(ui.get_text(), "0.5");
        assert_eq!(field().accessible_value().as_deref(), Some("0.5"));
        assert_eq!(lit(), ["0.5"]);
        assert_ne!(edits.take(), [] as [(); 0]);

        ui.set_text("2".into());
        pump(0);
        assert_eq!(field().accessible_value().as_deref(), Some("2"));
        assert_eq!(lit(), [] as [&str; 0]);

        ui.set_text("0,25".into());
        pump(0);
        assert_eq!(lit(), ["0.25"]);
    });
}
