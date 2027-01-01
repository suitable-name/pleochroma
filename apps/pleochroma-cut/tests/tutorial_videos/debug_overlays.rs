//! Debug mode's "during" screenshots: what dialogs, popups, overlays and windows are up.
//!
//! A step often opens a dialog, an overlay or a window, uses it and closes it again before its
//! "after" screenshots are taken, so nothing in the folder would show it. `debug_log` therefore
//! looks at this table before every input and after every longer hold; while anything in the table
//! is up it keeps a screenshot of the latest state in memory, and it writes that screenshot out as
//! `NN-during-<window>.png` when the table's answer changes (the thing was closed) or the step
//! ends. The table only reads flags the app already keeps; it changes nothing.

use pleochroma_cut::{
    BatchModel, CommandPaletteModel, CuttingModeModel, DesignSheetModel, EditorModel, ExportModel,
    HelpModel, JobCopyModel, JobEditModel, LibraryModel, MainWindow, PathsModel, PreferencesModel,
    RawTextModel, RemoteWorkerModel, RenderJobsModel, RetargetModel, RiBatchModel, RiChartModel,
    RiFieldModel, ShortcutsModel, SweepModel, TiltModel, ViewportModel,
    harness_support::{self, SecondaryWindow},
};
use slint::ComponentHandle;
use uiprobe::screenshot::Shot;

/// One thing that can be up and how to tell.
struct Probe {
    /// What the log calls it.
    name: &'static str,
    /// Whether it is up.
    is_up: fn(&MainWindow) -> bool,
}

/// The overlays of the main window. `every_dialog_of_the_main_window_has_a_debug_picture` in
/// `tests/rules/video_harness.rs` compares it with the dialogs the app mounts. The tutorial
/// browser is left out on purpose: every video opens and closes it in its setup.
const PROBES: &[Probe] = &[
    Probe {
        name: "Command Palette",
        is_up: |ui| ui.global::<CommandPaletteModel>().get_open(),
    },
    Probe {
        name: "Shortcuts",
        is_up: |ui| ui.global::<ShortcutsModel>().get_open(),
    },
    Probe {
        name: "Preferences",
        is_up: |ui| ui.global::<PreferencesModel>().get_dialog_open(),
    },
    Probe {
        name: "Cutting Mode",
        is_up: |ui| ui.global::<CuttingModeModel>().get_open(),
    },
    Probe {
        name: "Glossary",
        is_up: |ui| ui.global::<HelpModel>().get_glossary_open(),
    },
    Probe {
        name: "Render Jobs",
        is_up: |ui| ui.global::<RenderJobsModel>().get_panel_open(),
    },
    Probe {
        name: "Angle Sweep",
        is_up: |ui| ui.global::<SweepModel>().get_dialog_open(),
    },
    Probe {
        name: "Edit as Text",
        is_up: |ui| ui.global::<RawTextModel>().get_is_open(),
    },
    Probe {
        name: "New Design",
        is_up: |ui| ui.global::<EditorModel>().get_new_dialog_open(),
    },
    Probe {
        name: "Gear Remap",
        is_up: |ui| ui.global::<EditorModel>().get_gear_remap_open(),
    },
    Probe {
        name: "Anchor Explainer",
        is_up: |ui| ui.global::<EditorModel>().get_anchor_explainer_open(),
    },
    Probe {
        name: "Retarget",
        is_up: |ui| ui.global::<RetargetModel>().get_is_open(),
    },
    Probe {
        name: "Material Editor",
        is_up: |ui| ui.global::<ViewportModel>().get_material_editor_open(),
    },
    Probe {
        name: "Tilt Performance",
        is_up: |ui| ui.global::<TiltModel>().get_dialog_open(),
    },
    Probe {
        name: "Metadata Editor",
        is_up: |ui| ui.global::<LibraryModel>().get_metadata_editor_open(),
    },
    Probe {
        name: "Preview Batch",
        is_up: |ui| ui.global::<BatchModel>().get_preview_visible(),
    },
    Probe {
        name: "Tilt Batch",
        is_up: |ui| ui.global::<BatchModel>().get_tilt_visible(),
    },
    Probe {
        name: "Export Dialog",
        is_up: |ui| ui.global::<ExportModel>().get_is_open(),
    },
    Probe {
        name: "Edit Render Job",
        is_up: |ui| ui.global::<JobEditModel>().get_open(),
    },
    Probe {
        name: "Copy Render Job",
        is_up: |ui| ui.global::<JobCopyModel>().get_open(),
    },
    Probe {
        name: "Baseline Table",
        is_up: |ui| ui.global::<RetargetModel>().get_compare_open(),
    },
    Probe {
        name: "RI Chart",
        is_up: |ui| ui.global::<RiChartModel>().get_open(),
    },
    Probe {
        name: "RI Ranges Batch",
        is_up: |ui| ui.global::<RiBatchModel>().get_visible(),
    },
    // Popped out, the gallery is a secondary window and listed as one.
    Probe {
        name: "Design Paths",
        is_up: |ui| {
            let paths = ui.global::<PathsModel>();
            paths.get_gallery_open() && !paths.get_popped_out()
        },
    },
    Probe {
        name: "Design Sheet",
        is_up: |ui| ui.global::<DesignSheetModel>().get_open(),
    },
    Probe {
        name: "Import Designs",
        is_up: |ui| ui.global::<LibraryModel>().get_import_open(),
    },
    Probe {
        name: "Remote Coordinator",
        is_up: |ui| ui.global::<RemoteWorkerModel>().get_dialog_open(),
    },
    Probe {
        name: "Unsaved Changes",
        is_up: |ui| ui.global::<EditorModel>().get_unsaved_dialog_open(),
    },
    Probe {
        name: "Write Confirm",
        is_up: |ui| ui.global::<EditorModel>().get_write_confirm_open(),
    },
    Probe {
        name: "Restore at Start",
        is_up: |ui| {
            !ui.global::<EditorModel>()
                .get_startup_restore_path()
                .is_empty()
        },
    },
    Probe {
        name: "Render Again",
        is_up: |ui| ui.global::<JobEditModel>().get_requeue_question_open(),
    },
    Probe {
        name: "RI Export",
        is_up: |ui| ui.global::<RiFieldModel>().get_export_waiting(),
    },
    Probe {
        name: "Use the Coordinator",
        is_up: |ui| {
            ui.global::<RemoteWorkerModel>()
                .get_use_remote_prompt_open()
        },
    },
    Probe {
        name: "Close",
        is_up: |ui| ui.get_close_confirm_open(),
    },
];

/// The names of everything that is up now: the table's overlays, then the secondary windows.
#[must_use]
pub fn up_now(ui: &MainWindow) -> Vec<&'static str> {
    let windows = SecondaryWindow::ALL
        .into_iter()
        .filter(|which| harness_support::is_window_open(*which))
        .map(SecondaryWindow::label);
    PROBES
        .iter()
        .filter(|probe| (probe.is_up)(ui))
        .map(|probe| probe.name)
        .chain(windows)
        .collect()
}

/// The latest screenshots taken while `up` was up, waiting to be written when it goes away.
pub struct Pending {
    /// What was up when the pictures were taken.
    pub up: Vec<&'static str>,
    /// Every open window, named as in the file names.
    pub shots: Vec<(String, Shot)>,
}
