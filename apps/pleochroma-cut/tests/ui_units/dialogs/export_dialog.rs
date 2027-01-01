//! The export dialog: the keyboard, the ways of closing it, the progress block, the locked
//! states, the advanced settings note, the button widths and the tooltips, also the one with
//! the whole output folder, here and in Edit Render Job.

use crate::{pointer::tooltips_over, wrapping::wraps_at_words};
use pleochroma_cut_test_support::app_source::{parts, source};
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, ExportDialogUnit, ExportModel, HiddenExportValues,
    JobEditDialogUnit, JobEditModel, KeyboardHolder, KeyboardModel, LightingPresetItem,
    PreferencesModel, RemoteAvailabilityItem, RemoteWorkerModel, RenderJobsModel, SettingsModel,
    click, click_at, exists, find, find_id, focus_path, holds_focus, keyboard_is_held, keys,
    on_ui_thread, pump, type_text,
};
use pleochroma_rules::SlintTree;
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};
use std::{cell::Cell, rc::Rc};

/// The numbers `start_export` was called with.
type Start = (i32, i32, i32, i32, i32, i32);

const DIALOG: &str = "ExportDialogUnit::dialog";

/// The open export dialog; `KeyboardModel.holder` answers what the runtime holds.
fn export_dialog() -> ExportDialogUnit {
    let ui = ExportDialogUnit::new().expect("the unit is built");
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>()
        .on_holder(move || match weak.upgrade() {
            Some(ui) if focus_path(&ui).iter().any(|name| name.contains("LineEdit")) => {
                KeyboardHolder::Line
            }
            Some(ui) if !keyboard_is_held(&ui) => KeyboardHolder::Nothing,
            _ => KeyboardHolder::Control,
        });
    // Stands for the app's answer: the count of the dialog's starting renderer and slider, and
    // none for any other question, so a start shows what the dialog asked.
    ui.global::<ExportModel>()
        .on_still_samples(|engine, taps, raw| {
            if (engine, taps, raw.to_bits()) == (0, 16, 10.0_f32.to_bits()) {
                1024
            } else {
                0
            }
        });
    ui.global::<ExportModel>().set_is_open(true);
    pump(0);
    ui
}

/// Records every `start_export` of `ui`.
fn starts_of(ui: &ExportDialogUnit) -> Calls<Start> {
    let calls: Calls<Start> = Calls::default();
    let sink = calls.sink();
    ui.global::<ExportModel>().on_start_export(
        move |width, height, samples, space, target, bounces| {
            sink((width, height, samples, space, target, bounces));
        },
    );
    calls
}

/// Records every key that reaches the window behind the dialog.
fn leaks_of(ui: &ExportDialogUnit) -> Calls<SharedString> {
    let calls: Calls<SharedString> = Calls::default();
    ui.on_leaked(calls.sink());
    calls
}

/// Lets a removed button leave the window and the watcher run.
fn settle() {
    pump(0);
    pump(100);
    pump(100);
}

#[test]
fn the_export_dialog_keeps_the_keyboard_when_an_export_starts_and_ends() {
    on_ui_thread(|| {
        let ui = export_dialog();
        let leaked = leaks_of(&ui);
        let starts: Calls<Start> = Calls::default();
        let sink = starts.sink();
        let weak = ui.as_weak();
        ui.global::<ExportModel>().on_start_export(
            move |width, height, samples, space, target, bounces| {
                sink((width, height, samples, space, target, bounces));
                if let Some(ui) = weak.upgrade() {
                    ui.global::<ExportModel>().set_is_exporting(true);
                }
            },
        );
        let cancels: Rc<Cell<u32>> = Rc::default();
        let count = Rc::clone(&cancels);
        let weak = ui.as_weak();
        ui.global::<ExportModel>().on_cancel_export(move || {
            count.set(count.get() + 1);
            if let Some(ui) = weak.upgrade() {
                ui.global::<ExportModel>().set_is_exporting(false);
            }
        });
        assert!(holds_focus(&ui, DIALOG));

        keys(&ui, "Shift+Tab");
        keys(&ui, "Space");
        settle();
        assert_eq!(starts.take(), vec![(1920, 1080, 1024, 0, 0, 12)]);
        assert!(holds_focus(&ui, DIALOG));

        keys(&ui, "Shift+Tab");
        keys(&ui, "Shift+Tab");
        keys(&ui, "Space");
        settle();
        assert_eq!(cancels.get(), 1);
        assert!(holds_focus(&ui, DIALOG));

        keys(&ui, "Escape");
        assert!(!ui.global::<ExportModel>().get_is_open());
        assert_eq!(leaked.take(), [] as [slint::SharedString; 0]);
    });
}

#[test]
fn enter_starts_the_export_only_when_it_may() {
    on_ui_thread(|| {
        for (row, expected) in [1_usize, 0, 0, 0, 0].into_iter().enumerate() {
            let ui = export_dialog();
            let starts = starts_of(&ui);
            let model = ui.global::<ExportModel>();
            match row {
                1 => model.set_is_exporting(true),
                2 => model.set_preparing(1),
                3 => model.set_preparing(2),
                4 => ui.global::<RenderJobsModel>().set_job_running(true),
                _ => {}
            }
            pump(0);
            keys(&ui, "Return");
            pump(0);
            assert_eq!(starts.take().len(), expected, "row {row}");
        }

        let ui = export_dialog();
        let starts = starts_of(&ui);
        let leaked = leaks_of(&ui);
        click(&find(&ui, AccessibleRole::TextInput, "Filename Template"));
        type_text(&ui, "a");
        keys(&ui, "Return");
        pump(0);
        assert_eq!(starts.take().len(), 1);
        let template = ui.global::<ExportModel>().get_filename_template();
        assert!(template.ends_with('a'), "{template}");

        let ui = export_dialog();
        let starts = starts_of(&ui);
        let leaked_at_rest = leaks_of(&ui);
        keys(&ui, "Ctrl+S");
        assert_eq!(starts.take(), [] as [(i32, i32, i32, i32, i32, i32); 0]);
        assert_eq!(leaked_at_rest.take(), [] as [slint::SharedString; 0]);
        assert_eq!(leaked.take(), [] as [slint::SharedString; 0]);
    });
}

#[test]
fn tab_and_shift_tab_stay_in_the_export_dialog() {
    on_ui_thread(|| {
        let ui = export_dialog();
        let leaked = leaks_of(&ui);
        for key in ["Tab", "Shift+Tab", "Backtab"] {
            for press in 0..60 {
                keys(&ui, key);
                let path = focus_path(&ui);
                assert!(
                    path.iter().any(|name| name == DIALOG),
                    "{key} {press} {path:?}"
                );
                assert!(
                    !path.iter().any(|name| name == "ExportDialogUnit::behind"),
                    "{key} {press} {path:?}"
                );
            }
        }
        assert_eq!(leaked.take(), [] as [slint::SharedString; 0]);

        let ui = export_dialog();
        let starts = starts_of(&ui);
        let leaked = leaks_of(&ui);
        keys(&ui, "Backtab");
        keys(&ui, "Space");
        pump(0);
        assert_eq!(starts.take().len(), 1);
        assert_eq!(leaked.take(), [] as [slint::SharedString; 0]);
    });
}

#[test]
fn every_way_of_closing_keeps_a_running_export() {
    const HIDE: &str = "Close this window and keep exporting. The header shows the progress; click it to see this window again.";
    const CLOSE: &str = "Close this dialog.";
    on_ui_thread(|| {
        for (exporting, preparing, hint) in [
            (false, 0, CLOSE),
            (true, 0, HIDE),
            (false, 1, HIDE),
            (false, 2, CLOSE),
        ] {
            let runs_on = exporting || preparing == 1;
            for way in 0..4 {
                let ui = export_dialog();
                let cancels: Rc<Cell<u32>> = Rc::default();
                let count = Rc::clone(&cancels);
                let model = ui.global::<ExportModel>();
                model.on_cancel_export(move || count.set(count.get() + 1));
                model.set_is_exporting(exporting);
                model.set_preparing(preparing);
                pump(0);
                let row = format!("{exporting} {preparing} way {way}");
                assert_eq!(
                    find(&ui, AccessibleRole::Button, hint).accessible_enabled(),
                    Some(true),
                    "{row}"
                );
                assert_eq!(exists(&ui, "Run in Background"), runs_on, "{row}");
                match way {
                    0 => keys(&ui, "Escape"),
                    1 => click(&find(&ui, AccessibleRole::Button, hint)),
                    2 => click_at(&ui, 20.0, 2500.0),
                    _ if runs_on => {
                        let button = find(&ui, AccessibleRole::Button, "Run in Background");
                        assert_eq!(
                            button.accessible_description().as_deref(),
                            Some(HIDE),
                            "{row}"
                        );
                        click(&button);
                    }
                    _ => continue,
                }
                pump(0);
                assert!(!model.get_is_open(), "{row}");
                assert_eq!(model.get_is_exporting(), exporting, "{row}");
                assert_eq!(model.get_preparing(), preparing, "{row}");
                assert_eq!(cancels.get(), 0, "{row}");
            }
        }
    });
}

#[test]
fn the_progress_is_in_sight_in_the_smallest_window() {
    on_ui_thread(|| {
        let ui = export_dialog();
        pleochroma_cut_ui_units::resize!(ui, 720.0, 480.0);
        let model = ui.global::<ExportModel>();
        model.set_is_exporting(true);
        model.set_progress(0.42);
        model.set_eta_text("about 2 min left".into());
        model.set_progress_note("n".repeat(300).into());
        model.set_preset_total(5);
        model.set_preset_index(1);
        model.set_current_preset_label("m".repeat(80).into());
        pump(0);
        pump(200);
        let bar = find(&ui, AccessibleRole::ProgressIndicator, "Export Progress");
        let percent = find(&ui, AccessibleRole::Text, "42%");
        let cancel = find(&ui, AccessibleRole::Button, "Cancel Export");
        let card = find_id(&ui, "ExportDialog::card");
        let bar_top = bar.absolute_position().y;
        assert!(bar_top + bar.size().height <= cancel.absolute_position().y);
        assert!(percent.absolute_position().y >= card.absolute_position().y);
        assert!(percent.absolute_position().y + percent.size().height <= bar_top);
        assert!(cancel.absolute_position().y + cancel.size().height <= 480.0);
        assert!((card.size().width - 420.0).abs() < 0.5);
        let left = card.absolute_position().x;
        let right = left + card.size().width;
        for element in [&bar, &percent, &cancel] {
            let x = element.absolute_position().x;
            assert!(x >= left && x + element.size().width <= right);
        }
    });
}

#[test]
fn the_strip_above_the_buttons_says_what_there_is() {
    const STAGE: &str = "Computing the stone shadow... 45%";
    const RESULT: &str = "Exported to A.png";
    on_ui_thread(|| {
        let ui = export_dialog();
        let model = ui.global::<ExportModel>();
        model.set_is_exporting(true);
        model.set_progress(0.0);
        model.set_preset_total(1);
        model.set_preset_index(1);
        pump(0);
        for label in ["Rendering...", "0%", "Export Progress", "Preview"] {
            assert!(exists(&ui, label), "{label}");
        }
        assert!(!exists(&ui, "Rendering 2 of 1"));

        model.set_stage_text(STAGE.into());
        pump(0);
        assert!(exists(&ui, STAGE));
        assert!(!exists(&ui, "Rendering..."));

        model.set_eta_text("about 2 min left".into());
        pump(0);
        assert!(exists(&ui, "about 2 min left"));

        model.set_progress_note("A note.".into());
        pump(0);
        assert!(exists(&ui, "A note."));

        model.set_preset_total(5);
        model.set_current_preset_label("Daylight".into());
        pump(0);
        assert!(exists(&ui, "Rendering 2 of 5: Daylight"));
        model.set_current_preset_label("".into());
        pump(0);
        assert!(exists(&ui, "Rendering 2 of 5"));

        model.set_is_exporting(false);
        model.set_status_message(RESULT.into());
        pump(0);
        assert!(!exists(&ui, "Export Progress"));
        assert!(exists(&ui, RESULT));

        model.set_status_message(["One line of a long message."; 20].join("\n").into());
        pump(0);
        let note = find_id(&ui, "MessageStrip::note");
        let close = find(&ui, AccessibleRole::Button, "Close");
        assert!(note.size().height > 56.0);
        assert!(close.absolute_position().y - note.absolute_position().y <= 70.0);
    });
    assert!(wraps_at_words("ui/components/export_dialog.slint", "note"));
}

#[test]
fn the_export_card_has_one_width() {
    on_ui_thread(|| {
        let ui = export_dialog();
        for (width, height, x) in [(720.0, 480.0, 150.0), (1600.0, 900.0, 590.0)] {
            pleochroma_cut_ui_units::resize!(ui, width, height);
            pump(0);
            let card = find_id(&ui, "ExportDialog::card");
            assert!((card.size().width - 420.0).abs() < 0.5, "{width}");
            assert!((card.absolute_position().x - x).abs() < 0.5, "{width}");
            assert!(card.size().height <= height - 40.0, "{width}");
        }
    });
}

#[test]
fn the_export_dialog_is_locked_while_it_is_prepared() {
    const BUTTONS: [&str; 6] = [
        "Cancel Export",
        "Cancel",
        "Run in Background",
        "Close",
        "Add to Queue",
        "Start Export",
    ];
    on_ui_thread(|| {
        let ui = ExportDialogUnit::new().expect("the unit is built");
        let model = ui.global::<ExportModel>();
        let rows: [(bool, i32, &[&str], bool); 4] = [
            (false, 0, &["Close", "Add to Queue", "Start Export"], true),
            (false, 1, &["Cancel Export", "Run in Background"], false),
            (false, 2, &["Cancel"], false),
            (true, 0, &["Cancel Export", "Run in Background"], false),
        ];
        for (exporting, preparing, shown, enabled) in rows {
            model.set_is_exporting(exporting);
            model.set_preparing(preparing);
            pump(0);
            for label in BUTTONS {
                assert_eq!(
                    exists(&ui, label),
                    shown.contains(&label),
                    "{exporting} {preparing} {label}"
                );
            }
            assert_eq!(
                find(&ui, AccessibleRole::RadioButton, "4K").accessible_enabled(),
                Some(enabled),
                "{exporting} {preparing}"
            );
        }
    });
}

#[test]
fn the_simple_dialog_announces_a_remembered_bounce_cap() {
    const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";
    on_ui_thread(|| {
        for (bounce_index, custom_bounces, advanced, noted, asked) in [
            (0, 12, false, true, Some(4)),
            (2, 12, false, false, Some(12)),
            (-1, 20, false, true, Some(20)),
            (0, 12, true, false, None),
        ] {
            let ui = ExportDialogUnit::new().expect("the unit is built");
            ui.global::<SettingsModel>()
                .set_bounce_ladder(ModelRc::new(VecModel::from(vec![4, 8, 12, 24, 64, 128])));
            ui.global::<PreferencesModel>().set_simple_mode(!advanced);
            let seen: Rc<Cell<Option<(i32, i32)>>> = Rc::default();
            let record = Rc::clone(&seen);
            let model = ui.global::<ExportModel>();
            model.on_advanced_in_use(move |hidden: HiddenExportValues| {
                record.set(Some((hidden.max_bounces, hidden.compute_target_index)));
                hidden.max_bounces != 12
            });
            model.set_bounce_index(bounce_index);
            model.set_custom_bounces(custom_bounces);
            model.set_compute_target_index(1);
            pump(0);
            assert_eq!(exists(&ui, NOTE), noted, "{bounce_index} {advanced}");
            assert_eq!(
                seen.get(),
                asked.map(|bounces| (bounces, 1)),
                "{bounce_index} {advanced}"
            );
        }
    });
}

#[test]
fn the_preview_stays_while_the_diagnostics_are_traced() {
    const WAITING: &str = "Preview appears shortly...";
    const CAPTION: &str = "Preview (in progress, not the final file) \u{b7} 64 / 64 samples";
    const STAGE: &str = "Tracing Optical Diagnostics";
    on_ui_thread(|| {
        let ui = ExportDialogUnit::new().expect("the unit is built");
        let model = ui.global::<ExportModel>();
        model.set_is_exporting(true);
        pump(0);
        assert!(exists(&ui, WAITING));

        model.set_preview_samples_done(64);
        model.set_preview_samples_total(64);
        model.set_stage_text(STAGE.into());
        pump(0);
        assert!(!exists(&ui, WAITING));
        assert!(exists(&ui, CAPTION));
        assert!(exists(&ui, STAGE));
    });
}

#[test]
fn the_export_dialog_names_the_stage_above_the_bar() {
    const STAGE: &str = "Computing the stone shadow... 45%";
    on_ui_thread(|| {
        let ui = ExportDialogUnit::new().expect("the unit is built");
        let model = ui.global::<ExportModel>();
        model.set_is_exporting(true);
        pump(0);
        assert!(exists(&ui, "Rendering..."));

        model.set_stage_text(STAGE.into());
        pump(0);
        assert!(exists(&ui, STAGE));
        assert!(!exists(&ui, "Rendering..."));

        model.set_stage_text("".into());
        pump(0);
        assert!(exists(&ui, "Rendering..."));
    });
}

/// Fails when a fixed button of the footer is narrower than its label, or the row leaves the card.
#[test]
fn the_footer_of_the_export_dialog_fits_its_labels_and_its_card() {
    on_ui_thread(|| {
        let ui = export_dialog();
        let button = |label: &str| find(&ui, AccessibleRole::Button, label);
        let wide = |label: &str, expected: f32| {
            let width = button(label).size().width;
            assert!((width - expected).abs() < 0.5, "{label}: {width}");
        };
        let row = |labels: &[&str]| {
            let card = find_id(&ui, "ExportDialog::card").absolute_position().x;
            let spans: Vec<(f32, f32)> = labels
                .iter()
                .map(|label| {
                    let element = button(label);
                    let left = element.absolute_position().x;
                    (left, left + element.size().width)
                })
                .collect();
            assert!((spans[0].0 - card - 16.0).abs() < 0.5, "{spans:?}");
            for pair in spans.windows(2) {
                assert!((pair[1].0 - pair[0].1 - 8.0).abs() < 0.5, "{spans:?}");
            }
            let end = spans[spans.len() - 1].1;
            assert!((end - card - 404.0).abs() < 0.5, "{spans:?}");
        };

        wide("Change...", 110.0);
        wide("Close", 75.0);
        wide("Add to Queue", 152.0);
        row(&["Close", "Add to Queue", "Start Export"]);

        ui.global::<ExportModel>().set_is_exporting(true);
        pump(0);
        wide("Run in Background", 207.0);
        row(&["Cancel Export", "Run in Background"]);
    });
}

/// Fails when a pill of the Ray-Traced anti-aliasing reads out another sentence.
#[test]
fn the_anti_aliasing_pills_explain_themselves() {
    on_ui_thread(|| {
        let ui = export_dialog();
        ui.global::<ExportModel>().set_engine_index(1);
        pump(0);
        for (label, said) in [
            ("Off", "One ray per pixel, no smoothing of edges."),
            (
                "4\u{d7}",
                "4 rays at fixed places in every pixel. More rays give smoother edges and take longer.",
            ),
            (
                "8\u{d7}",
                "8 rays at fixed places in every pixel. More rays give smoother edges and take longer.",
            ),
            (
                "16\u{d7}",
                "16 rays at fixed places in every pixel. More rays give smoother edges and take longer.",
            ),
        ] {
            let pill = find(&ui, AccessibleRole::RadioButton, label);
            assert_eq!(
                pill.accessible_description().as_deref(),
                Some(said),
                "{label}"
            );
        }
    });
}

/// Fails when the diagnostics box does not explain itself, or does not say why it is grey.
#[test]
fn the_diagnostics_box_says_why_it_is_off() {
    const LABEL: &str = "Include Optical Diagnostics (4 Samples/Pixel)";
    const HINT: &str = "Also save a copy of the picture with the optical diagnostics drawn over it, and a legend file.";
    const TRACED: &str = "Only a Path-Traced export can carry the diagnostics.";
    const RUNNING: &str = "An export is running.";
    const QUEUE: &str = "The pictures are being added to the queue.";
    on_ui_thread(|| {
        let ui = export_dialog();
        let model = ui.global::<ExportModel>();
        for (engine, exporting, preparing, enabled, said) in [
            (0, false, 0, true, HINT),
            (1, false, 0, false, TRACED),
            (0, true, 0, false, RUNNING),
            (1, true, 0, false, RUNNING),
            (0, false, 1, false, RUNNING),
            (0, false, 2, false, QUEUE),
        ] {
            model.set_engine_index(engine);
            model.set_is_exporting(exporting);
            model.set_preparing(preparing);
            pump(0);
            let row = format!("{engine} {exporting} {preparing}");
            let check = find(&ui, AccessibleRole::Checkbox, LABEL);
            assert_eq!(check.accessible_enabled(), Some(enabled), "{row}");
            assert_eq!(
                check.accessible_description().as_deref(),
                Some(said),
                "{row}"
            );
            assert_eq!(tooltips_over(&ui, &check), 1, "{row}");
        }

        model.set_preparing(0);
        model.set_engine_index(1);
        pump(0);
        let fire = find(&ui, AccessibleRole::Checkbox, "Fire");
        assert_eq!(tooltips_over(&ui, &fire), 1);
    });
}

/// The text of the tooltip inside the element `folder_field` of a Slint file.
fn folder_tooltip_text(path: &str) -> Option<String> {
    parts(path).iter().find_map(|part| {
        let tree = SlintTree::new(part);
        let field = tree
            .blocks()
            .iter()
            .position(|block| block.name == "folder-field")?;
        tree.descendants(field)
            .into_iter()
            .filter(|&id| tree.blocks()[id].kind == "TooltipText")
            .flat_map(|id| tree.bindings(id))
            .find(|binding| binding.name == "text")
            .map(|binding| binding.value)
    })
}

/// Fails when a shortened output folder cannot be read whole on hover.
#[test]
fn the_whole_export_folder_can_be_read() {
    const BASE: &str = r"C:\Users\name\OneDrive\my_long_*_folder\";
    on_ui_thread(|| {
        let folder = format!("{BASE}{}", "a".repeat(80));

        let ui = export_dialog();
        let model = ui.global::<ExportModel>();
        for directory in [folder.as_str(), ""] {
            model.set_directory(directory.into());
            pump(0);
            let field = find_id(&ui, "ExportOutputLocation::folder-field");
            assert_eq!(tooltips_over(&ui, &field), 1, "{directory:?}");
        }

        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        job.set_open(true);
        for (directory, expected) in [(folder.as_str(), 1), ("", 0)] {
            job.set_output_folder(directory.into());
            pump(0);
            let field = find_id(&ui, "FolderRow::folder-field");
            assert_eq!(tooltips_over(&ui, &field), expected, "{directory:?}");
        }
    });

    let export = "ui/components/export_dialog/output_location.slint";
    assert_eq!(
        folder_tooltip_text(export).as_deref(),
        Some(r#"@markdown("\{root.folder_hint}")"#)
    );
    assert_eq!(
        folder_tooltip_text("ui/components/render_jobs/job_edit_dialog.slint").as_deref(),
        Some(r#"@markdown("\{JobEditModel.output_folder}")"#)
    );
    let tree = SlintTree::new(&source(export));
    let hint = (0..tree.blocks().len())
        .flat_map(|id| tree.bindings(id))
        .find(|binding| binding.name == "folder-hint")
        .map_or_default(|binding| binding.value);
    assert!(hint.contains("ExportModel.directory"), "{hint}");
    assert!(
        hint.contains("The first export asks for a folder."),
        "{hint}"
    );
}

/// Fails when a caption of the dialog stands twice or opens no tooltip.
#[test]
fn every_caption_of_the_export_dialog_explains_itself() {
    on_ui_thread(|| {
        let ui = export_dialog();
        ui.global::<PreferencesModel>().set_simple_mode(false);
        ui.global::<RemoteWorkerModel>()
            .set_availability(RemoteAvailabilityItem {
                configured: true,
                reachable_render_capable: true,
            });
        let model = ui.global::<ExportModel>();
        model.set_compute_target_index(2);
        pump(0);
        let check = |caption: &str| {
            let found = ElementHandle::find_by_accessible_label(&ui, caption).count();
            assert_eq!(found, 1, "{caption}");
            let element = find(&ui, AccessibleRole::Text, caption);
            assert_eq!(tooltips_over(&ui, &element), 1, "{caption}");
        };
        for caption in [
            "Output Location",
            "Filename Template:",
            "Output Size",
            "Color Space",
            "Compute",
            "Transfer",
            "Max Ray Bounces",
            "Renderer",
            "Sample Count (Higher = Slower, Smoother)",
        ] {
            check(caption);
        }
        model.set_engine_index(1);
        pump(0);
        check("Anti-Aliasing");
    });
}

#[test]
fn export_lighting_reports_its_selection_and_refuses_activation_while_locked() {
    const LABEL: &str = "Soft light, uses an HDR map";
    on_ui_thread(|| {
        let ui = export_dialog();
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let model = ui.global::<ExportModel>();
        let set_selected = |selected| {
            model.set_fanout_presets(ModelRc::new(VecModel::from(vec![LightingPresetItem {
                id: "soft".into(),
                name: "Soft light".into(),
                built_in: false,
                export_usable: true,
                has_env_map: true,
                selected,
            }])));
            pump(0);
        };
        let calls = Calls::<i32>::default();
        model.on_toggle_preset_selected(calls.sink());
        set_selected(false);

        let row = || find(&ui, AccessibleRole::Checkbox, LABEL);
        assert_eq!(row().accessible_checked(), Some(false));
        row().invoke_accessible_default_action();
        assert_eq!(calls.take(), [0]);

        set_selected(true);
        assert_eq!(row().accessible_checked(), Some(true));
        model.set_preparing(1);
        pump(0);
        assert_eq!(row().accessible_enabled(), Some(false));
        assert_eq!(row().accessible_checked(), Some(true));
        assert_eq!(
            row().accessible_description().as_deref(),
            Some("Export settings are locked. This lighting keeps its selection.")
        );
        row().invoke_accessible_default_action();
        assert_eq!(calls.take(), [] as [i32; 0]);

        model.set_preparing(0);
        pump(0);
        assert_eq!(row().accessible_checked(), Some(true));
        row().invoke_accessible_default_action();
        assert_eq!(calls.take(), [0]);
    });
}

#[test]
fn target_noise_keeps_its_choice_when_export_settings_lock() {
    const TARGET: &str = "Target Noise";
    on_ui_thread(|| {
        let ui = export_dialog();
        let model = ui.global::<ExportModel>();
        ui.global::<SettingsModel>()
            .set_adaptive_sampling_build(true);
        model.set_adaptive_sampling(true);
        model.set_target_noise_index(2);
        pump(0);

        let target = || find(&ui, AccessibleRole::Combobox, TARGET);
        assert_eq!(target().accessible_value().as_deref(), Some("Draft"));
        assert_eq!(tooltips_over(&ui, &target()), 1);
        model.set_preparing(1);
        pump(0);
        assert_eq!(target().accessible_enabled(), Some(false));
        assert_eq!(
            target().accessible_description().as_deref(),
            Some("Export settings are locked.")
        );
        assert_eq!(tooltips_over(&ui, &target()), 1);
        assert_eq!(target().accessible_value().as_deref(), Some("Draft"));

        model.set_preparing(0);
        model.set_target_noise_index(0);
        pump(0);
        assert_eq!(target().accessible_value().as_deref(), Some("Fine"));
    });
}

/// Fails when the path cache boxes are greyed out instead of left out while the path cache
/// cannot be used, or stay usable with the Ray-Traced renderer.
#[test]
fn the_path_cache_controls_are_left_out_without_the_path_cache() {
    const BOX: &str = "Path Cache";
    const KEEP: &str = "Keep for Re-Renders";
    on_ui_thread(|| {
        let ui = export_dialog();
        let model = ui.global::<ExportModel>();
        for (available, engine, cache, shown, enabled, keep) in [
            (false, 0, true, false, false, false),
            (true, 0, false, true, true, false),
            (true, 0, true, true, true, true),
            (true, 1, true, true, false, false),
        ] {
            model.set_path_cache_available(available);
            model.set_engine_index(engine);
            model.set_path_cache(cache);
            pump(0);
            let row = format!("{available} {engine} {cache}");
            assert_eq!(exists(&ui, BOX), shown, "{row}");
            if shown {
                let check = find(&ui, AccessibleRole::Checkbox, BOX);
                assert_eq!(check.accessible_enabled(), Some(enabled), "{row}");
            }
            assert_eq!(exists(&ui, KEEP), keep, "{row}");
        }
        assert!(exists(&ui, "The path cache is for the path tracer."));
    });
}
