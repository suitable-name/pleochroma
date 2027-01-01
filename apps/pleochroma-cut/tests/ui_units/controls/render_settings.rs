//! The render settings: the pickers of the ray bounces, the live compute choice, the script
//! export and the saved lightings.

mod ray_bounces;
mod saved_lightings;

use std::{cell::RefCell, collections::VecDeque};

use pleochroma_cut_test_support::app_source::source;
use pleochroma_cut_ui_units::{
    DesignLightingModel, DesignLightingSectionUnit, LightingSectionUnit, SaveLightingAnswer, ViewportModel, keys, type_text,
    AccessibleRole, Calls, ExportComputeAndBouncesUnit, ExportModel,
    PreferencesModel, RemoteAvailabilityItem, RemoteWorkerModel, RenderOutputTabUnit, SettingsModel,
    TransferWords, click, exists, find, on_ui_thread,
    pump, LiveComputePickerUnit, RenderJobsModel, ScriptExportPhase, ScriptExportSectionUnit,
    focus_path,
};
use slint::ComponentHandle;

fn configure(ui: &LiveComputePickerUnit, configured: bool) {
    ui.global::<RemoteWorkerModel>()
        .set_availability(RemoteAvailabilityItem {
            configured,
            reachable_render_capable: false,
        });
    pump(0);
}

#[test]
fn the_live_picker_says_how_to_get_a_coordinator() {
    on_ui_thread(|| {
        let ui = LiveComputePickerUnit::new().expect("the unit is built");
        ui.global::<RemoteWorkerModel>()
            .set_availability_reason("MARK".into());
        let segment = |label: &str| find(&ui, AccessibleRole::RadioButton, label);

        configure(&ui, false);
        assert_eq!(segment("Local Only").accessible_enabled(), Some(true));
        for label in ["Remote Only", "Local + Remote"] {
            assert_eq!(segment(label).accessible_enabled(), Some(false), "{label}");
            assert_eq!(
                segment(label).accessible_description().as_deref(),
                Some("MARK"),
                "{label}"
            );
        }
        assert!(exists(&ui, "No coordinator is set up"));

        configure(&ui, true);
        for (label, hint) in [
            (
                "Remote Only",
                "Hand the whole live picture to the coordinator.",
            ),
            (
                "Local + Remote",
                "Trace the live picture on this computer and on the coordinator together.",
            ),
        ] {
            assert_eq!(segment(label).accessible_enabled(), Some(true), "{label}");
            assert_eq!(
                segment(label).accessible_description().as_deref(),
                Some(hint),
                "{label}"
            );
        }
        assert!(!exists(&ui, "No coordinator is set up"));
    });
}

#[test]
fn the_render_tab_reads_the_transfer_from_the_same_list() {
    const NAMES: [&str; 3] = [
        "Progressive (Full Data)",
        "Full Data, When Finished",
        "Final Picture (Denoised)",
    ];
    on_ui_thread(|| {
        let ui = LiveComputePickerUnit::new().expect("the unit is built");
        let settings = ui.global::<SettingsModel>();
        configure(&ui, true);
        for (index, name) in (0..).zip(NAMES) {
            settings.set_live_compute_target_index(2);
            settings.set_live_transfer_index(index);
            pump(0);
            for other in NAMES {
                assert_eq!(exists(&ui, other), other == name, "{index}: {other}");
            }
        }
        settings.set_live_compute_target_index(0);
        pump(0);
        for name in NAMES {
            assert!(!exists(&ui, name), "{name}");
        }
    });
}

#[test]
fn the_script_choices_are_short_and_the_address_has_its_own_line() {
    const LINE: &str = "Coordinator: render-box.local:7878";
    const HERE: &str = "This Computer";
    const BOTH: &str = "This Computer + Coordinator";
    const THERE: &str = "Coordinator Only";
    on_ui_thread(|| {
        let ui = ScriptExportSectionUnit::new().expect("the unit is built");
        let jobs = ui.global::<RenderJobsModel>();
        let remote = ui.global::<RemoteWorkerModel>();
        jobs.set_script_remote_label("render-box.local:7878".into());
        remote.set_availability(RemoteAvailabilityItem {
            configured: true,
            reachable_render_capable: false,
        });
        pump(0);
        let pill = |label: &str| find(&ui, AccessibleRole::RadioButton, label);
        for label in [HERE, BOTH, THERE] {
            let _ = pill(label);
        }
        assert!(!exists(&ui, LINE));

        for (label, index, line) in [(BOTH, 1, true), (THERE, 2, true), (HERE, 0, false)] {
            click(&pill(label));
            pump(600);
            assert_eq!(jobs.get_script_target_index(), index, "{label}");
            assert_eq!(exists(&ui, LINE), line, "{label}");
        }

        remote.set_availability(RemoteAvailabilityItem {
            configured: false,
            reachable_render_capable: false,
        });
        remote.set_availability_reason("REASON".into());
        pump(0);
        click(&pill(THERE));
        assert_eq!(jobs.get_script_target_index(), 0);
        for label in [BOTH, THERE] {
            assert_eq!(pill(label).accessible_enabled(), Some(false), "{label}");
            assert_eq!(
                pill(label).accessible_description().as_deref(),
                Some("REASON"),
                "{label}"
            );
        }
    });
}

#[test]
fn the_script_folder_box_says_what_happens_without_it() {
    on_ui_thread(|| {
        let ui = ScriptExportSectionUnit::new().expect("the unit is built");
        let jobs = ui.global::<RenderJobsModel>();
        let folder = find(
            &ui,
            AccessibleRole::Checkbox,
            "Put the Finished Pictures and Videos in the Script Folder",
        );
        assert_eq!(
            folder.accessible_description().as_deref(),
            Some("Without this, each picture or video goes to the folder its job was added with.")
        );
        click(&folder);
        assert!(jobs.get_script_outputs_beside());
    });
}

/// The export button is greyed out while an export runs, each state says why, and the line
/// and the hint of Cancel follow the state.
#[test]
fn the_export_button_says_what_it_waits_for() {
    const EXPORT: &str = "Choose Folder and Export";
    const LINE: &str = "Writing the script folder...";
    const CHOOSE: &str = "Choose where the script folder goes, then write it.";
    const NO_JOBS: &str = "There are no unfinished jobs to export.";
    const ASKING: &str = "Choose a folder in the open dialog first.";
    const WRITING: &str = "The script folder is being written.";
    const CLOSE_WRITING: &str = "Close this section. The script folder is still written.";
    const CLOSE: &str = "Close this section without writing anything.";
    on_ui_thread(|| {
        let ui = ScriptExportSectionUnit::new().expect("the unit is built");
        let jobs = ui.global::<RenderJobsModel>();
        let exports = Calls::<()>::default();
        let sink = exports.sink();
        jobs.on_export_script(move || sink(()));
        let cases = [
            (2, ScriptExportPhase::Idle, true, CHOOSE),
            (0, ScriptExportPhase::Idle, false, NO_JOBS),
            (2, ScriptExportPhase::Choosing, false, ASKING),
            (2, ScriptExportPhase::Writing, false, WRITING),
            (0, ScriptExportPhase::Writing, false, WRITING),
        ];
        for (count, phase, enabled, said) in cases {
            jobs.set_script_job_count(count);
            jobs.set_script_phase(phase);
            pump(600);
            let row = format!("{count}, {phase:?}");
            let button = find(&ui, AccessibleRole::Button, EXPORT);
            assert_eq!(button.accessible_enabled(), Some(enabled), "{row}");
            assert_eq!(button.accessible_description().as_deref(), Some(said), "{row}");
            let writing = phase == ScriptExportPhase::Writing;
            assert_eq!(exists(&ui, LINE), writing, "{row}");
            let close = find(&ui, AccessibleRole::Button, "Cancel");
            let close_said = if writing { CLOSE_WRITING } else { CLOSE };
            assert_eq!(close.accessible_description().as_deref(), Some(close_said), "{row}");
            click(&button);
            assert_eq!(exports.take().len(), usize::from(enabled), "{row}");
        }
    });
}

const NAME_FIELD: &str = "Name for the Saved Lighting";
const REPLACE: &str = "Replace the saved lighting Shop";
const KEEP: &str = "Keep the old look of the saved lighting Shop";

type SaveCalls = Calls<(String, bool, bool)>;

/// A save that asks first.
fn asks() -> SaveLightingAnswer {
    SaveLightingAnswer {
        saved: false,
        question: "Q?".into(),
    }
}

fn stores() -> SaveLightingAnswer {
    SaveLightingAnswer {
        saved: true,
        question: "".into(),
    }
}

/// The section with the name row open, "Shop" typed and Enter pressed once. The program
/// answers the saves with `answers` in order, then refuses without a question.
fn saved_as_shop(answers: Vec<SaveLightingAnswer>) -> (LightingSectionUnit, SaveCalls) {
    let ui = LightingSectionUnit::new().expect("the unit is built");
    let calls = SaveCalls::default();
    let sink = calls.sink();
    let answers = RefCell::new(VecDeque::from(answers));
    let model = ui.global::<ViewportModel>();
    model.on_suggest_lighting_name(|| "Tent".into());
    model.on_save_lighting(move |name, with_pose, replace| {
        sink((name.to_string(), with_pose, replace));
        answers.borrow_mut().pop_front().unwrap_or_default()
    });
    click(&find(&ui, AccessibleRole::Button, "Save Current..."));
    pump(0);
    let _ = find(&ui, AccessibleRole::TextInput, NAME_FIELD);
    type_text(&ui, "Shop");
    keys(&ui, "Return");
    pump(0);
    (ui, calls)
}

fn call(with_pose: bool, replace: bool) -> (String, bool, bool) {
    ("Shop".to_owned(), with_pose, replace)
}

fn typed_name(ui: &LightingSectionUnit) -> Option<String> {
    find(ui, AccessibleRole::TextInput, NAME_FIELD)
        .accessible_value()
        .map(|text| text.to_string())
}

/// Enter saves; a taken name is asked about, only "Replace" replaces, and the question goes
/// with its name, with "Keep", with the camera pose switch and with the row.
#[test]
fn the_section_asks_before_it_replaces() {
    on_ui_thread(|| {
        let (ui, calls) = saved_as_shop(vec![stores()]);
        assert_eq!(calls.take(), [call(false, false)]);
        assert!(!exists(&ui, NAME_FIELD));
    });
    on_ui_thread(|| {
        let (ui, calls) = saved_as_shop(vec![asks(), stores()]);
        assert!(exists(&ui, "Q?"));
        click(&find(&ui, AccessibleRole::Button, REPLACE));
        pump(0);
        assert_eq!(calls.take(), [call(false, false), call(false, true)]);
        assert!(!exists(&ui, NAME_FIELD) && !exists(&ui, "Q?"));
    });
    on_ui_thread(|| {
        let (ui, calls) = saved_as_shop(vec![asks()]);
        click(&find(&ui, AccessibleRole::Button, KEEP));
        pump(0);
        assert!(!exists(&ui, "Q?"));
        assert_eq!(typed_name(&ui).as_deref(), Some("Shop"));
        assert_eq!(calls.take(), [call(false, false)]);
    });
    on_ui_thread(|| {
        let (ui, calls) = saved_as_shop(vec![asks()]);
        // The question holds the keyboard: the field takes it back before more is typed.
        click(&find(&ui, AccessibleRole::TextInput, NAME_FIELD));
        keys(&ui, "End");
        type_text(&ui, "2");
        assert!(!exists(&ui, "Q?"));
        assert_eq!(typed_name(&ui).as_deref(), Some("Shop2"));
        assert_eq!(calls.take(), [call(false, false)]);
    });
}

#[test]
fn the_question_of_a_save_goes_with_the_switch_and_with_the_row() {
    on_ui_thread(|| {
        let (ui, calls) = saved_as_shop(vec![asks(), asks()]);
        click(&find(
            &ui,
            AccessibleRole::Checkbox,
            "Include the camera pose",
        ));
        pump(0);
        assert!(!exists(&ui, "Q?"));
        assert_eq!(calls.take(), [call(false, false)]);
        keys(&ui, "Return");
        pump(0);
        assert_eq!(calls.take(), [call(true, false)]);
        assert!(exists(&ui, "Q?"));
    });
    on_ui_thread(|| {
        let (ui, _calls) = saved_as_shop(vec![asks()]);
        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        pump(0);
        assert!(!exists(&ui, NAME_FIELD) && !exists(&ui, "Q?"));
        click(&find(&ui, AccessibleRole::Button, "Save Current..."));
        pump(0);
        assert_eq!(typed_name(&ui).as_deref(), Some("Tent"));
        assert!(!exists(&ui, "Q?"));
    });
    on_ui_thread(|| {
        let (ui, _calls) = saved_as_shop(Vec::new());
        assert_eq!(typed_name(&ui).as_deref(), Some("Shop"));
        assert!(!exists(&ui, "Q?"));
    });
    on_ui_thread(|| {
        let (ui, calls) = saved_as_shop(vec![asks(), asks()]);
        // Enter on the question keeps the old lighting; the next one is in the field again.
        keys(&ui, "Return");
        pump(0);
        assert_eq!(calls.take(), [call(false, false)]);
        assert!(!exists(&ui, "Q?"));
        keys(&ui, "Return");
        pump(0);
        assert_eq!(calls.take(), [call(false, false)]);
        assert!(exists(&ui, "Q?"));
    });
}

/// The Render tab in Advanced, with every card as it is at the start.
fn render_tab() -> RenderOutputTabUnit {
    let ui = RenderOutputTabUnit::new().expect("the render tab unit is built");
    ui.global::<PreferencesModel>().set_simple_mode(false);
    pump(0);
    ui
}

/// The summary of the library picture card uses the words of the picked buttons, and exactly
/// those buttons are checked.
#[test]
fn the_library_card_says_what_its_buttons_say() {
    on_ui_thread(|| {
        let ui = render_tab();
        click(&find(&ui, AccessibleRole::Button, "Library Preview Images"));
        pump(500);
        let settings = ui.global::<SettingsModel>();
        for (renderer, renderer_word) in [(0, "Path-Traced"), (1, "Ray-Traced")] {
            for (index, word) in [(2, "White"), (1, "Gray"), (3, "Black"), (0, "Gray")] {
                settings.set_thumbnail_renderer_index(renderer);
                settings.set_thumbnail_backdrop_index(index);
                pump(0);
                let card = find(&ui, AccessibleRole::Button, "Library Preview Images");
                let summary = format!("{renderer_word} · {word}");
                assert_eq!(card.accessible_description().as_deref(), Some(summary.as_str()));
                for name in ["Path-Traced", "Ray-Traced", "White", "Gray", "Black"] {
                    let button = find(&ui, AccessibleRole::RadioButton, name);
                    assert_eq!(
                        button.accessible_checked(),
                        Some(name == renderer_word || name == word),
                        "{name} at renderer {renderer}, backdrop {index}"
                    );
                }
            }
        }
    });
}

/// "Target Samples", "Denoise Live View" and "Fire" work through the rows with a hint, and a
/// screen reader hears each hint.
#[test]
fn the_render_rows_keep_their_values_and_hints() {
    on_ui_thread(|| {
        let ui = render_tab();
        let settings = ui.global::<SettingsModel>();
        settings.set_target_samples_exponent(8.0);
        settings.set_ray_fire(true);
        ui.global::<RemoteWorkerModel>().set_denoise_enabled(true);
        let samples = Calls::default();
        settings.on_target_samples_changed(samples.sink());
        let denoise = Calls::default();
        ui.global::<RemoteWorkerModel>()
            .on_denoise_toggled(denoise.sink());
        let fire = Calls::default();
        settings.on_ray_fire_selected(fire.sink());
        click(&find(&ui, AccessibleRole::Button, "Ray-Traced View"));
        pump(500);

        let said = |role: AccessibleRole, label: &str| {
            find(&ui, role, label)
                .accessible_description()
                .unwrap_or_default()
                .to_string()
        };
        for (role, label, start) in [
            (
                AccessibleRole::Slider,
                "Target Samples",
                "Target Samples: how many light paths",
            ),
            (
                AccessibleRole::Checkbox,
                "Denoise Live View",
                "Denoise live view: smooth the grain",
            ),
            (AccessibleRole::Checkbox, "Fire", "Separate three color rays"),
        ] {
            let text = said(role, label);
            assert!(text.starts_with(start), "{label}: {text}");
        }

        let on_slider = (0..80).any(|_| {
            keys(&ui, "Tab");
            focus_path(&ui).iter().any(|name| name.contains("Slider"))
        });
        assert!(on_slider, "Tab never reaches the slider");
        keys(&ui, "Right");
        pump(0);
        assert_eq!(samples.take(), [9]);

        click(&find(&ui, AccessibleRole::Checkbox, "Denoise Live View"));
        assert_eq!(denoise.take(), [false]);
        click(&find(&ui, AccessibleRole::Checkbox, "Fire"));
        assert_eq!(fire.take(), [false]);
    });
}

/// Each segment of the row "Smoothing" has its own sentence and one tooltip, and a bar without
/// `hints` has neither.
#[test]
fn the_smoothing_segments_of_the_render_tab_explain_themselves() {
    on_ui_thread(|| {
        let ui = render_tab();
        let card = |label: &str| {
            click(&find(&ui, AccessibleRole::Button, label));
            pump(500);
        };
        // Its row "While moving" has a segment "Off" too.
        card("Live View Details");
        card("Ray-Traced View");

        let segment = |label: &str| find(&ui, AccessibleRole::RadioButton, label);
        let off = "One ray per pixel, no smoothing of edges.";
        assert_eq!(segment("Off").accessible_description().as_deref(), Some(off));
        for rays in [4, 8, 16] {
            let sentence = format!(
                "{rays} rays at fixed places in every pixel. \
                 More rays give smoother edges and take longer."
            );
            let said = segment(&format!("{rays}\u{d7}")).accessible_description();
            assert_eq!(said.as_deref(), Some(sentence.as_str()), "{rays}");
        }
        assert_eq!(crate::pointer::tooltips_over(&ui, &segment("8\u{d7}")), 1);

        card("Library Preview Images");
        let gray = segment("Gray").accessible_description().unwrap_or_default();
        assert_eq!(gray, "");
    });
}

/// The tab asks the rule with the preset among the values, and only Simple shows the note.
#[test]
fn the_high_tile_raises_no_advanced_note() {
    const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";
    on_ui_thread(|| {
        let ui = RenderOutputTabUnit::new().expect("the render tab unit is built");
        let preferences = ui.global::<PreferencesModel>();
        preferences.set_simple_mode(true);
        let settings = ui.global::<SettingsModel>();
        // 3 is the index of `QualityPreset::Custom`, 2 the default rung of the bounce ladder.
        settings.on_advanced_in_use(|v| v.quality_preset_index == 3 && v.bounce_index != 2);
        for (preset, bounces, shown) in [(0, 2, false), (1, 2, false), (2, 3, false), (3, 3, true)]
        {
            settings.set_quality_preset_index(preset);
            settings.set_bounce_index(bounces);
            pump(0);
            assert_eq!(exists(&ui, NOTE), shown, "preset {preset}, rung {bounces}");
        }
        preferences.set_simple_mode(false);
        pump(0);
        assert!(!exists(&ui, NOTE));
    });
    let literals = source("ui/components/parameters_panel/render_output_tab.slint").literals();
    for named in [
        "preview size and samples",
        "backdrop",
        "motion preview",
        "compute choices",
        "Fire",
        "a custom bounce count",
    ] {
        assert!(
            literals
                .iter()
                .any(|literal| literal.text.contains("The Simple interface hides")
                    && literal.text.contains(named)),
            "{named}"
        );
    }
}

/// Tabs `stops` times, then presses the button `name` with Space, a click and the accessible
/// action.
fn every_way_to_press(ui: &DesignLightingSectionUnit, stops: usize, name: &str) {
    for _ in 0..stops {
        keys(ui, "Tab");
    }
    keys(ui, "Space");
    pump(600);
    let button = find(ui, AccessibleRole::Button, name);
    click(&button);
    button.invoke_accessible_default_action();
    pump(0);
}

#[test]
fn the_lighting_of_a_design_can_be_kept_and_forgotten() {
    const USE: &str = "Use This Lighting for This Design";
    const FORGET: &str = "Forget for This Design";
    const NO_DESIGN: &str = "Open or create a design to save lighting for it.";
    for (available, has_saved) in [(false, false), (true, false), (true, true)] {
        on_ui_thread(move || {
            let ui = DesignLightingSectionUnit::new().expect("the unit is built");
            let model = ui.global::<DesignLightingModel>();
            let uses = Calls::<()>::default();
            let sink = uses.sink();
            model.on_use_for_design(move || sink(()));
            let forgets = Calls::<()>::default();
            let sink = forgets.sink();
            model.on_forget_for_design(move || sink(()));
            model.set_available(available);
            model.set_has_saved(has_saved);
            model.set_summary("Saved: Tent".into());
            pump(0);
            let row = format!("{available}, {has_saved}");

            let button = find(&ui, AccessibleRole::Button, USE);
            assert_eq!(button.accessible_enabled(), Some(available), "{row}");
            every_way_to_press(&ui, 1, USE);
            assert_eq!(uses.take().len(), if available { 3 } else { 0 }, "{row}");
            assert_eq!(
                button.accessible_description().as_deref() == Some("Open or create a design first."),
                !available,
                "{row}"
            );
            assert_eq!(exists(&ui, NO_DESIGN), !available, "{row}");
            assert_eq!(exists(&ui, "Saved: Tent"), has_saved, "{row}");
            assert_eq!(exists(&ui, FORGET), has_saved, "{row}");
            if has_saved {
                every_way_to_press(&ui, 1, FORGET);
                assert_eq!(forgets.take().len(), 3, "{row}");
            }

            let heading = find(&ui, AccessibleRole::Text, "Lighting This Design Opens With");
            let said = heading
                .accessible_description()
                .map_or_default(|text| text.to_string());
            assert!(said.contains("library") && !said.contains("catalog"), "{said}");
        });
    }
}

#[test]
fn the_export_dialog_shows_the_words_for_its_compute_choice() {
    on_ui_thread(|| {
        let ui = ExportComputeAndBouncesUnit::new().expect("the unit is built");
        let remote = ui.global::<RemoteWorkerModel>();
        let export = ui.global::<ExportModel>();
        let settings = ui.global::<SettingsModel>();
        remote.on_transfer_words(|compute, share, video| TransferWords {
            full_data: format!("full hint {compute} {share} {video}").into(),
            final_picture: format!("final hint {compute} {share} {video}").into(),
            full_data_note: format!("full note {compute} {share} {video}").into(),
            final_picture_note: format!("final note {compute} {share} {video}").into(),
        });
        let hint = |label: &str| {
            find(&ui, AccessibleRole::RadioButton, label).accessible_description()
        };

        remote.set_availability(RemoteAvailabilityItem {
            configured: true,
            reachable_render_capable: true,
        });
        export.set_compute_target_index(2);
        export.set_transfer_index(1);
        settings.set_contribute_to_final_picture(true);
        pump(0);
        assert!(exists(&ui, "final note 2 true false"));
        assert!(!exists(&ui, "full note 2 true false"));
        assert_eq!(
            hint("Final Picture Only").as_deref(),
            Some("final hint 2 true false")
        );
        assert_eq!(
            hint("Full Data").as_deref(),
            Some("full hint 2 true false")
        );

        settings.set_contribute_to_final_picture(false);
        pump(0);
        assert!(exists(&ui, "final note 2 false false"));
        assert_eq!(
            hint("Final Picture Only").as_deref(),
            Some("final hint 2 false false")
        );

        export.set_transfer_index(0);
        pump(0);
        assert!(exists(&ui, "full note 2 false false"));
        assert!(!exists(&ui, "final note 2 false false"));

        export.set_compute_target_index(1);
        pump(0);
        assert!(exists(&ui, "full note 1 false false"));

        remote.set_availability(RemoteAvailabilityItem {
            configured: true,
            reachable_render_capable: false,
        });
        pump(0);
        assert!(!exists(&ui, "Transfer"));
        for compute in 0..3 {
            for share in [false, true] {
                let note = format!("full note {compute} {share} false");
                assert!(!exists(&ui, &note), "{note}");
            }
        }
    });
}
