use std::{cell::Cell, rc::Rc};

use pleochroma_cut_ui_units::{
    BatchModel, Calls, CommandPaletteModel, CuttingModeModel, DesignSheetModel, EditorModel, ExportModel,
    GuideModel, GuidePane, GuideStepData, HelpModel, JobCopyModel, JobEditModel, KeyboardHolder, KeyboardModel, LibraryModel,
    ParametersDockMetrics, ParametersModel, PhysicscolorModel, PreferencesModel,
    RadvWorkaroundModel, RawTextModel,
    RemoteWorkerModel,
    RenderJobsModel, RetargetModel, RiBatchModel, RiChartModel, RiFieldModel, ShortcutsModel,
    SweepModel, TiltModel, TutorialsModel, TypedDrafts, UpdateModel, ViewportModel,
    WindowStateUnit, on_ui_thread, pump,
};
use slint::{ComponentHandle, ModelRc, VecModel};

fn assert_state(ui: &WindowStateUnit, title: &str, dialog: bool, overlay: bool) {
    assert_eq!(ui.get_open_dialog(), title);
    assert_eq!(ui.get_dialog_open(), dialog, "{title}");
    assert_eq!(ui.get_overlay_open(), overlay, "{title}");
}

#[test]
fn the_window_names_the_dialog_that_is_open() {
    on_ui_thread(|| {
        let ui = WindowStateUnit::new().expect("the unit is built");
        macro_rules! named {
            ($model:ident, $setter:ident, $title:expr) => {{
                let model = ui.global::<$model>();
                model.$setter(true);
                assert_state(&ui, $title, true, true);
                model.$setter(false);
                assert_state(&ui, "", false, false);
            }};
        }

        named!(HelpModel, set_glossary_open, "Glossary");
        named!(ShortcutsModel, set_open, "Keyboard Shortcuts");
        ui.global::<EditorModel>().set_enabled(true);
        named!(PreferencesModel, set_first_run_tour_pending, "Welcome to Pleochroma Cut");
        assert!(!ui.get_welcome());
        named!(PreferencesModel, set_dialog_open, "Preferences");
        named!(JobCopyModel, set_open, "Copy to Materials");
        named!(JobEditModel, set_open, "Edit Render Job");
        named!(RawTextModel, set_is_open, "Edit as Text");
        named!(TutorialsModel, set_browser_open, "Tutorials");
        named!(SweepModel, set_dialog_open, "Angle Sweep");
        named!(RiChartModel, set_open, "RI Chart");
        named!(ExportModel, set_is_open, "Export High-Resolution Render");
        named!(RenderJobsModel, set_panel_open, "Render Jobs");
        named!(RiBatchModel, set_visible, "Compute RI Ranges");
        named!(BatchModel, set_tilt_visible, "Tilt Curves");
        named!(BatchModel, set_preview_visible, "Preview Images");
        named!(LibraryModel, set_metadata_editor_open, "Edit Design Metadata");
        named!(EditorModel, set_gear_remap_open, "Confirm Index Remap");
        named!(RetargetModel, set_compare_open, "Compare to Baseline");
        named!(RetargetModel, set_is_open, "Retarget for Material");
        named!(EditorModel, set_new_dialog_open, "New Design");
        named!(TiltModel, set_dialog_open, "Tilt Performance");
        named!(ViewportModel, set_material_editor_open, "Gem Material Editor");

        let remote = ui.global::<RemoteWorkerModel>();
        remote.invoke_open_dialog();
        assert_state(&ui, "Remote Coordinator", true, true);
        remote.invoke_close_dialog();
        assert_state(&ui, "", false, false);
    });
}

#[test]
fn the_window_names_the_topmost_open_dialog() {
    on_ui_thread(|| {
        let ui = WindowStateUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        let help = ui.global::<HelpModel>();
        editor.set_new_dialog_open(true);
        help.set_glossary_open(true);
        assert_state(&ui, "Glossary", true, true);
        editor.set_new_dialog_open(false);
        help.set_glossary_open(false);

        let jobs = ui.global::<RenderJobsModel>();
        let edit = ui.global::<JobEditModel>();
        jobs.set_panel_open(true);
        edit.set_open(true);
        assert_state(&ui, "Edit Render Job", true, true);
        jobs.set_panel_open(false);
        edit.set_open(false);

        let retarget = ui.global::<RetargetModel>();
        retarget.set_is_open(true);
        retarget.set_compare_open(true);
        assert_state(&ui, "Compare to Baseline", true, true);
    });
}

#[test]
fn questions_cutting_mode_and_the_palette_count_as_open_without_a_title() {
    on_ui_thread(|| {
        let ui = WindowStateUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        let physics = ui.global::<PhysicscolorModel>();
        let remote = ui.global::<RemoteWorkerModel>();
        let job_edit = ui.global::<JobEditModel>();
        let ri_field = ui.global::<RiFieldModel>();
        let palette = ui.global::<CommandPaletteModel>();
        let cutting = ui.global::<CuttingModeModel>();

        let rows: &[&dyn Fn(bool)] = &[
            &|open| editor.set_anchor_explainer_open(open),
            &|open| editor.set_unsaved_dialog_open(open),
            &|open| editor.set_write_confirm_open(open),
            &|open| editor.set_startup_restore_path(if open { "previous.pleo" } else { "" }.into()),
            &|open| {
                physics.set_ui_enabled(open);
                physics.set_color_conflict_name(if open { "Ruby" } else { "" }.into());
            },
            &|open| remote.set_use_remote_prompt_open(open),
            &|open| ui.set_close_question_open(open),
            &|open| job_edit.set_requeue_question_open(open),
            &|open| ri_field.set_export_waiting(open),
            &|open| palette.set_open(open),
            &|open| cutting.set_open(open),
        ];
        for (row, set_open) in rows.iter().enumerate() {
            set_open(true);
            assert!(ui.get_dialog_open(), "row {row}");
            assert_state(&ui, "", true, true);
            set_open(false);
            assert_state(&ui, "", false, false);
        }
    });
}

#[test]
fn both_write_questions_count_as_open() {
    on_ui_thread(|| {
        let ui = WindowStateUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        let covered = || {
            pump(0);
            assert_eq!(ui.get_open_dialog(), "", "a question has no dialog name");
            ui.get_overlay_open()
        };
        let mut seen = vec![covered()];
        editor.set_write_confirm_open(true);
        seen.push(covered());
        editor.set_write_confirm_open(false);
        seen.push(covered());
        editor.set_startup_restore_path("C:/work/round.psdd".into());
        seen.push(covered());
        editor.set_startup_restore_path("".into());
        seen.push(covered());
        assert_eq!(seen, [false, true, false, true, false]);
    });
}

/// Text typed into removed fields is applied on a call home, but never under a field that is
/// being typed in.
#[test]
fn a_call_home_settles_removed_fields_only_while_no_text_is_typed() {
    on_ui_thread(|| {
        let ui = WindowStateUnit::new().expect("the unit is built");
        let settled = Calls::<()>::default();
        let sink = settled.sink();
        ui.global::<TypedDrafts>()
            .on_settle_removed(move || sink(()));
        let holder = Rc::new(Cell::new(KeyboardHolder::Control));
        let held = Rc::clone(&holder);
        ui.global::<KeyboardModel>().on_holder(move || held.get());
        pump(0);

        let mut calls = 0;
        for (holds, expected) in [
            (KeyboardHolder::Control, 1),
            (KeyboardHolder::Line, 1),
            (KeyboardHolder::Text, 1),
            (KeyboardHolder::Nothing, 2),
            (KeyboardHolder::Popup, 3),
        ] {
            holder.set(holds);
            ui.global::<KeyboardModel>().invoke_call_home();
            pump(0);
            calls += settled.take().len();
            assert_eq!(calls, expected, "{holds:?}");
        }
        pump(0);
        assert_eq!(settled.take(), [] as [(); 0]);
    });
}

/// Leaving a place or folding the panel removes fields: their text is applied in the same pass.
#[test]
fn a_change_of_place_settles_the_fields_it_removes_at_once() {
    on_ui_thread(|| {
        let ui = WindowStateUnit::new().expect("the unit is built");
        let settled = Calls::<()>::default();
        let sink = settled.sink();
        ui.global::<TypedDrafts>()
            .on_settle_removed(move || sink(()));
        pump(0);
        assert_eq!(settled.take().len(), 0, "at the start");

        for (place, expected) in [(1, 1), (1, 0), (0, 1)] {
            ui.set_state_tab(place);
            pump(0);
            assert_eq!(settled.take().len(), expected, "place {place}");
        }

        ui.global::<ParametersModel>().set_open(false);
        pump(0);
        assert_eq!(settled.take().len(), 1, "the fold");
    });
}

/// A step opens the tab the model names for it, whatever its target is called.
#[test]
fn a_step_opens_the_tab_of_its_control() {
    on_ui_thread(|| {
        let ui = WindowStateUnit::new().expect("the unit is built");
        let guide = ui.global::<GuideModel>();
        let parameters = ui.global::<ParametersModel>();
        let step = |target: &str, target_pane: GuidePane, target_tab: i32| GuideStepData {
            highlight_target: target.into(),
            target_pane,
            target_tab,
            ..GuideStepData::default()
        };
        guide.set_steps(ModelRc::new(VecModel::from(vec![
            step("a", GuidePane::SidePanel, 0),
            step("b", GuidePane::SidePanel, 3),
            step("c", GuidePane::Picture, -1),
            step("d", GuidePane::None, -1),
        ])));
        pump(0);

        for (index, expected) in [(0, Some(0)), (1, Some(3)), (2, None), (3, None)] {
            parameters.set_open(false);
            guide.set_step_index(index);
            guide.set_open(true);
            pump(0);
            let opened = parameters.get_open().then(|| parameters.get_panel_tab());
            assert_eq!(opened, expected, "step {index}");
        }
    });
}

type Row = (fn(&WindowStateUnit), fn(&WindowStateUnit) -> bool);

/// A term of a condition, switched on and off.
type Term = (&'static str, fn(&WindowStateUnit, bool));

/// A start-up question: its name, how it is asked and whether it shows.
type Question = (
    &'static str,
    fn(&WindowStateUnit, bool),
    fn(&WindowStateUnit) -> bool,
);

const QUESTIONS: [Question; 2] = [
    (
        "new versions",
        |ui, on| ui.global::<UpdateModel>().set_consent_pending(on),
        WindowStateUnit::get_consent,
    ),
    (
        "RADV",
        |ui, on| ui.global::<RadvWorkaroundModel>().set_prompt_pending(on),
        WindowStateUnit::get_radv,
    ),
];

macro_rules! flag {
    ($model:ident, $setter:ident) => {
        (
            concat!(stringify!($model), ".", stringify!($setter)),
            |ui: &WindowStateUnit, on: bool| ui.global::<$model>().$setter(on),
        )
    };
}

/// Every dialog and question of the window.
const DIALOG_FLAGS: &[Term] = &[
    flag!(EditorModel, set_new_dialog_open),
    flag!(EditorModel, set_gear_remap_open),
    flag!(EditorModel, set_anchor_explainer_open),
    flag!(EditorModel, set_unsaved_dialog_open),
    flag!(EditorModel, set_write_confirm_open),
    ("startup_restore_path", |ui, on| {
        ui.global::<EditorModel>()
            .set_startup_restore_path(if on { "previous.pleo" } else { "" }.into());
    }),
    flag!(RetargetModel, set_is_open),
    flag!(RetargetModel, set_compare_open),
    flag!(ViewportModel, set_material_editor_open),
    flag!(TiltModel, set_dialog_open),
    flag!(LibraryModel, set_metadata_editor_open),
    flag!(LibraryModel, set_import_open),
    flag!(BatchModel, set_preview_visible),
    flag!(BatchModel, set_tilt_visible),
    flag!(RiBatchModel, set_visible),
    flag!(RenderJobsModel, set_panel_open),
    flag!(ShortcutsModel, set_open),
    flag!(PreferencesModel, set_dialog_open),
    flag!(HelpModel, set_glossary_open),
    flag!(TutorialsModel, set_browser_open),
    flag!(RawTextModel, set_is_open),
    flag!(SweepModel, set_dialog_open),
    flag!(CuttingModeModel, set_open),
    flag!(ExportModel, set_is_open),
    flag!(JobEditModel, set_open),
    flag!(JobEditModel, set_requeue_question_open),
    flag!(JobCopyModel, set_open),
    flag!(RiChartModel, set_open),
    flag!(RiFieldModel, set_export_waiting),
    flag!(CommandPaletteModel, set_open),
    flag!(DesignSheetModel, set_open),
    flag!(RemoteWorkerModel, set_use_remote_prompt_open),
    ("remote coordinator", |ui, on| {
        let remote = ui.global::<RemoteWorkerModel>();
        if on {
            remote.invoke_open_dialog();
        } else {
            remote.invoke_close_dialog();
        }
    }),
    ("close question", |ui, on| ui.set_close_question_open(on)),
    ("color conflict", |ui, on| {
        let physics = ui.global::<PhysicscolorModel>();
        physics.set_ui_enabled(on);
        physics.set_color_conflict_name(if on { "Chrome" } else { "" }.into());
    }),
];

const _: () = assert!(DIALOG_FLAGS.len() >= 32);

#[test]
fn start_up_questions_wait_for_every_dialog() {
    on_ui_thread(|| {
        for (question, ask, shows) in QUESTIONS {
            let ui = WindowStateUnit::new().expect("the unit is built");
            ui.global::<EditorModel>().set_enabled(true);
            ask(&ui, true);
            for &(name, set) in DIALOG_FLAGS {
                pump(0);
                assert!(shows(&ui), "{question} before {name}");
                set(&ui, true);
                pump(0);
                assert!(!shows(&ui), "{question} under {name}");
                set(&ui, false);
                pump(0);
                assert!(shows(&ui), "{question} after {name}");
            }
        }
    });
}

#[test]
fn the_other_conditions_of_the_start_up_questions_hold() {
    const TERMS: [Term; 3] = [
        ("disabled editor", |ui, on| ui.global::<EditorModel>().set_enabled(!on)),
        ("tour pending", |ui, on| {
            ui.global::<PreferencesModel>().set_first_run_tour_pending(on);
        }),
        ("guide open", |ui, on| ui.global::<GuideModel>().set_open(on)),
    ];
    on_ui_thread(|| {
        for (question, ask, shows) in QUESTIONS {
            let ui = WindowStateUnit::new().expect("the unit is built");
            ui.global::<EditorModel>().set_enabled(true);
            ask(&ui, true);
            for (name, set) in TERMS {
                set(&ui, true);
                pump(0);
                assert!(!shows(&ui), "{question} with {name}");
                set(&ui, false);
                pump(0);
                assert!(shows(&ui), "{question} after {name}");
            }
            ask(&ui, false);
            pump(0);
            assert!(!shows(&ui), "{question} not pending");
        }

        let ui = WindowStateUnit::new().expect("the unit is built");
        ui.global::<EditorModel>().set_enabled(true);
        ui.global::<UpdateModel>().set_consent_pending(true);
        ui.global::<RadvWorkaroundModel>().set_prompt_pending(true);
        pump(0);
        assert!(ui.get_consent() && !ui.get_radv());
        ui.global::<UpdateModel>().set_consent_pending(false);
        pump(0);
        assert!(ui.get_radv());
    });
}

#[test]
fn the_startup_questions_wait_for_the_look() {
    on_ui_thread(|| {
        let rows: [Row; 3] = [
            (
                |ui| {
                    ui.global::<PreferencesModel>()
                        .set_first_run_tour_pending(true);
                },
                WindowStateUnit::get_welcome,
            ),
            (
                |ui| ui.global::<UpdateModel>().set_consent_pending(true),
                WindowStateUnit::get_consent,
            ),
            (
                |ui| ui.global::<RadvWorkaroundModel>().set_prompt_pending(true),
                WindowStateUnit::get_radv,
            ),
        ];
        for (ask, open) in rows {
            let ui = WindowStateUnit::new().expect("the unit is built");
            let editor = ui.global::<EditorModel>();
            editor.set_enabled(true);
            ask(&ui);
            editor.set_startup_restore_pending(true);
            assert!(!open(&ui));
            editor.set_startup_restore_pending(false);
            assert!(open(&ui));
            editor.set_startup_restore_path("x.psdd".into());
            assert!(!open(&ui));
        }
    });
}

fn check_waits(ui: &WindowStateUnit, visible: impl Fn() -> bool) {
    let editor = ui.global::<EditorModel>();
    let batch = ui.global::<BatchModel>();
    let palette = ui.global::<CommandPaletteModel>();
    let guide = ui.global::<GuideModel>();
    let preferences = ui.global::<PreferencesModel>();
    let cases: &[(&str, &dyn Fn(bool))] = &[
        ("preview offer", &|open| batch.set_preview_visible(open)),
        ("write question", &|open| editor.set_write_confirm_open(open)),
        ("palette", &|open| palette.set_open(open)),
        ("guide", &|open| guide.set_open(open)),
        ("welcome tour", &|open| preferences.set_first_run_tour_pending(open)),
        ("disabled editor", &|disabled| editor.set_enabled(!disabled)),
        ("recovery lookup", &|pending| editor.set_startup_restore_pending(pending)),
    ];
    assert!(visible());
    assert_state(ui, "", false, true);
    for &(name, block) in cases {
        block(true);
        assert!(!visible(), "{name}");
        block(false);
        assert!(visible(), "after {name}");
    }
}

#[test]
fn the_drawn_width_follows_the_room_and_the_choice_stays() {
    on_ui_thread(|| {
        let ui = WindowStateUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        let guide = ui.global::<GuideModel>();
        ui.global::<LibraryModel>().set_panel_collapsed(false);
        editor.set_dock_width(900.0);
        let near = |left: f32, right: f32| (left - right).abs() < 0.5;
        // Window width, guide open, the widest, the drawn width.
        for (width, open, widest, drawn) in [
            (1700.0, false, 914.0, 900.0),
            (1700.0, true, 642.0, 642.0),
            (1386.0, false, 600.0, 600.0),
            (1200.0, false, 714.0, 714.0),
            (900.0, false, 600.0, 600.0),
            (2400.0, false, 1000.0, 900.0),
            (1700.0, false, 914.0, 900.0),
        ] {
            guide.set_open(open);
            ui.set_state_width(width);
            pump(0);
            let case = format!("{width} px, guide {open}");
            assert!(near(ui.get_tiers_width_max(), widest), "{case}");
            assert!(near(ui.get_tiers_width(), drawn), "{case}");
            assert!(near(editor.get_dock_width(), 900.0), "{case}");
        }
        for (chosen, drawn) in [(500.0, 600.0), (1200.0, 914.0)] {
            editor.set_dock_width(chosen);
            pump(0);
            assert!(near(ui.get_tiers_width(), drawn), "a choice of {chosen}");
        }
    });
}

#[test]
fn the_panel_the_guide_and_the_toast_use_the_drawn_width() {
    on_ui_thread(|| {
        let ui = WindowStateUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        let parameters = ui.global::<ParametersModel>();
        let metrics = ui.global::<ParametersDockMetrics>();
        ui.global::<LibraryModel>().set_panel_collapsed(false);
        ui.global::<GuideModel>().set_open(true);
        editor.set_dock_width(900.0);
        ui.set_state_width(1700.0);
        pump(0);
        assert!(ui.get_edit_wide());
        let panel = |wanted: f32| (ui.get_panel_width() - wanted).abs() < 0.5;
        assert!(panel(642.0), "Tiers: {}", ui.get_panel_width());

        parameters.set_tiers_shown(false);
        pump(0);
        assert!(panel(metrics.get_open_width()), "look tab: {}", ui.get_panel_width());

        parameters.set_open(false);
        pump(0);
        assert!(panel(metrics.get_rail_width()), "folded: {}", ui.get_panel_width());
    });
}

#[test]
fn folding_the_list_for_lack_of_width_is_not_saved() {
    on_ui_thread(|| {
        let ui = WindowStateUnit::new().expect("the unit is built");
        let library = ui.global::<LibraryModel>();
        let saved = Calls::<bool>::default();
        library.on_panel_collapsed_changed(saved.sink());
        library.set_panel_collapsed(false);
        ui.set_state_tab(0);
        let collapsed_at = |width: f32| {
            ui.set_state_width(width);
            pump(0);
            library.get_panel_collapsed()
        };
        let by_hand = |collapsed: bool| {
            library.set_panel_collapsed(collapsed);
            pump(0);
        };

        // Room to spare, the last width with room, one less, and room again.
        assert!(!collapsed_at(1600.0));
        assert!(!collapsed_at(1386.0));
        assert!(collapsed_at(1385.0));
        assert!(!collapsed_at(1600.0));

        // A fold by hand is never reopened.
        by_hand(true);
        assert!(collapsed_at(1600.0));
        assert!(collapsed_at(1300.0));
        assert!(collapsed_at(1600.0));

        // Opened by hand while there is no room: left open.
        by_hand(false);
        assert!(collapsed_at(1300.0));
        by_hand(false);
        assert!(!collapsed_at(1290.0));
        assert!(!collapsed_at(1600.0));

        // Another tab has no such rule.
        ui.set_state_tab(1);
        pump(0);
        assert!(!collapsed_at(1300.0));

        assert_eq!(saved.take(), [] as [bool; 0]);
    });
}

#[test]
fn startup_questions_wait_for_the_window_to_be_ready() {
    on_ui_thread(|| {
        let ui = WindowStateUnit::new().expect("the unit is built");
        ui.global::<EditorModel>().set_enabled(true);
        let update = ui.global::<UpdateModel>();
        update.set_consent_pending(true);
        check_waits(&ui, || ui.get_consent());

        update.set_consent_pending(false);
        ui.global::<RadvWorkaroundModel>().set_prompt_pending(true);
        check_waits(&ui, || ui.get_radv());
        update.set_consent_pending(true);
        assert!(ui.get_consent());
        assert!(!ui.get_radv());
        update.set_consent_pending(false);
        assert!(ui.get_radv());
    });
}
