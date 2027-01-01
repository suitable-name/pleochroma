//! The overlay and panel states of the click-through passes (`overlays.rs`): how each one is
//! reached from a fresh app, which component its controls live in, and which controls the pass
//! must not press.
//!
//! A state's `open` function uses the route the app itself uses (a model flag or callback that the
//! normal route ends in, or the header button for the popups). `scope` is what the pass is
//! limited to (the dialog, the panel). A `Component` that is not on screen, or a `Popup` that
//! added no control, is a finding of the state.
//!
//! Deny rules: the pass runs in a throw-away profile that is rebuilt after every visible change,
//! so destroying data is harmless and is NOT denied here (unlike a whole-window pass). Only
//! what leaves the profile or runs long is denied: `smoke::COMMON_DENY`.

use crate::support::{
    HarnessApp,
    app::pump,
    driving, reach,
    smoke::{DenyMatch, DenyRule},
    waits::WORKER,
};
use uiprobe::AccessibleRole;
use pleochroma_cut::{
    CommandPaletteModel, EditorModel, ExportModel, GuideModel, HelpModel, LibraryModel,
    PreferencesModel, RawTextModel, RemoteWorkerModel, RenderJobsModel, RetargetModel,
    ShaderCacheModel, ShortcutsModel, SweepModel, TiltModel, TiltVideoExportModel, TutorialsModel,
    UpdateModel, VariantsModel, harness_routes::control::Control,
};
pub use pleochroma_cut::harness_effects::Scope;
use slint::ComponentHandle;

/// What the app holds before the state's `open` function runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Base {
    /// The freshly started app.
    Startup,
    /// The fixture designs in the library, the first row selected.
    Library,
    /// A template design in the editor.
    Design,
    /// A template design in the editor with one undoable edit made.
    Edited,
}

/// One state of the click-through passes.
pub struct State {
    /// Name used in findings.
    pub name: &'static str,
    /// What the app holds first.
    pub base: Base,
    /// What the pass is limited to.
    pub scope: Scope,
    /// Controls (by label) the pass leaves alone, on top of `smoke::COMMON_DENY`.
    pub deny: &'static [DenyRule],
    /// The start of each warning or error that reaching this state, or a press in it, shows on
    /// purpose.
    pub expects: &'static [&'static str],
    /// Reaches the state, or says what it could not reach.
    pub open: fn(&HarnessApp) -> Result<(), String>,
}

pub(super) const fn deny(mode: DenyMatch, pattern: &'static str, reason: &'static str) -> DenyRule {
    DenyRule::label(mode, pattern, reason)
}

pub(super) const NONE: &[DenyRule] = &[];
/// Preferences: switching the update check on is a GitHub request.
pub(super) const DENY_UPDATE_CHECK: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "check for new versions",
    "network: switching it on starts an update check (UpdateModel.enabled_changed)",
)];
/// The buttons of the tilt video that start a long job.
pub(super) const DENY_VIDEO: &[DenyRule] = &[
    deny(
        DenyMatch::Contains,
        "start video export",
        "long job: renders every frame of the sweep",
    ),
    deny(
        DenyMatch::Contains,
        "add to queue",
        "queues a long video job",
    ),
    deny(
        DenyMatch::Contains,
        "run in background",
        "long job: the running video export",
    ),
    deny(
        DenyMatch::Contains,
        "re-render",
        "long job: renders the tilt curve on the GPU",
    ),
];
pub(super) const DENY_JOBS: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "run next",
    "long job: renders the next queued job",
)];
pub(super) const DENY_REMOTE: &[DenyRule] = &[
    deny(
        DenyMatch::Contains,
        "save",
        "network: saving an endpoint makes later renders connect",
    ),
    deny(DenyMatch::Contains, "test", "network"),
    deny(DenyMatch::Contains, "switch", "network"),
];
pub(super) const DENY_FILTERS: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "compute missing",
    "long job: renders a tilt curve for every design that lacks one",
)];
const DENY_PREVIEW_BATCH: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "generate",
    "long job: renders previews",
)];
const DENY_TILT_BATCH: &[DenyRule] = &[deny(
    DenyMatch::Exact,
    "compute",
    "long job: renders tilt curves for the whole set",
)];
pub(super) const DENY_PERFORMANCE: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "re-render",
    "long job: renders the tilt curve on the GPU",
)];
/// "Pair With" is a menu of actions: a pick opens the Angle Sweep over the whole window and the box
/// shows its first entry again. The scenarios of `tune_identity.rs` drive it.
pub(super) const DENY_TUNE_PAIR: &[DenyRule] = &[deny(
    DenyMatch::Exact,
    "pair with",
    "a pick opens the Angle Sweep instead of staying in the box",
)];
pub(super) const DENY_SWEEP: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "run sweep",
    "long job: solves the design at every angle of the range",
)];

// ---------------------------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------------------------

mod routes;
mod stone_cards;

pub(super) use stone_cards::pieces;

pub(in crate::scenarios) use routes::{jobs_with_row_ids, jobs_with_rows};
pub(super) use routes::{
    design_tab, edit_tab, field, fold_panel, inspector, list_of, open_cutting_mode, open_popup,
    open_with, parameters, parameters_stone_open, press_and_scroll, press_until, press_within, seen,
    show_panel, shows, simple_interface, slider, strings, text_mark, to_mark, two_tiers_selected,
    type_text, wait_retarget_checked, wait_solved,
};

/// A state that expects no message.
pub(in crate::scenarios) const fn state(
    name: &'static str,
    base: Base,
    scope: Scope,
    deny: &'static [DenyRule],
    open: fn(&HarnessApp) -> Result<(), String>,
) -> State {
    State {
        name,
        base,
        scope,
        deny,
        expects: &[],
        open,
    }
}

mod design_panels;
use design_panels::{design_panel_states_rest, design_panel_states_window};

// ---------------------------------------------------------------------------------------------
// The lists
// ---------------------------------------------------------------------------------------------

/// Overlays that need no data at all.
pub fn startup_states() -> Vec<State> {
    let mut states = startup_dialog_states();
    states.extend(startup_popup_states());
    states
}

/// The dialogs and panels of [`startup_states`].
fn startup_dialog_states() -> Vec<State> {
    vec![
        state(
            "Shortcuts",
            Base::Startup,
            Scope::Component("ShortcutOverlay"),
            NONE,
            |a| {
                a.ui().global::<ShortcutsModel>().set_open(true);
                Ok(())
            },
        ),
        state(
            "Preferences",
            Base::Startup,
            Scope::Component("PreferencesDialog"),
            DENY_UPDATE_CHECK,
            |a| {
                a.ui().global::<PreferencesModel>().set_dialog_open(true);
                Ok(())
            },
        ),
        state(
            "Command palette",
            Base::Startup,
            Scope::Component("CommandPalette"),
            NONE,
            |a| {
                a.ui().global::<CommandPaletteModel>().invoke_open_palette();
                Ok(())
            },
        ),
        state(
            "Glossary",
            Base::Startup,
            Scope::Component("GlossaryDialog"),
            NONE,
            |a| {
                a.ui().global::<HelpModel>().invoke_open_glossary("".into());
                Ok(())
            },
        ),
        state(
            "Tutorial browser",
            Base::Startup,
            Scope::Component("TutorialBrowser"),
            NONE,
            |a| {
                a.ui().global::<TutorialsModel>().invoke_open_browser();
                Ok(())
            },
        ),
        state(
            "Render jobs, empty",
            Base::Startup,
            Scope::Component("RenderJobsPanel"),
            DENY_JOBS,
            |a| {
                a.ui().global::<RenderJobsModel>().set_panel_open(true);
                Ok(())
            },
        ),
        state(
            "Render jobs, script export",
            Base::Startup,
            Scope::Component("RenderJobsPanel"),
            DENY_JOBS,
            |a| {
                let jobs = a.ui().global::<RenderJobsModel>();
                jobs.set_panel_open(true);
                jobs.set_script_open(true);
                Ok(())
            },
        ),
        state(
            "Remote coordinator",
            Base::Startup,
            Scope::Component("RemoteWorkerDialog"),
            DENY_REMOTE,
            |a| {
                a.ui().global::<RemoteWorkerModel>().invoke_open_dialog();
                Ok(())
            },
        ),
    ]
}

/// The popups, banners and cards of [`startup_states`].
fn startup_popup_states() -> Vec<State> {
    vec![
        state(
            "Filters popup",
            Base::Library,
            Scope::Popup("FilterPanel"),
            DENY_FILTERS,
            |a| {
                super::overlays::live_filter_ranges(a)?;
                open_popup(a, Control::named("Filters"))
            },
        ),
        state(
            "Import dialog",
            Base::Startup,
            Scope::Component("ImportDialog"),
            NONE,
            |a| open_popup(a, Control::named("Import")),
        ),
        state(
            "Update banner",
            Base::Startup,
            Scope::Component("UpdateBanner"),
            NONE,
            |a| {
                let update = a.ui().global::<UpdateModel>();
                update.set_notice_text("Version 9.9.9 is available.".into());
                update.set_notice_visible(true);
                Ok(())
            },
        ),
        state(
            "Shader cache card",
            Base::Startup,
            Scope::Component("ShaderCacheCard"),
            NONE,
            |a| {
                // The build never starts under the harness seams
                // (`bridge::shader_cache::start`), so the card is raised the way its UI timer
                // raises it.
                let card = a.ui().global::<ShaderCacheModel>();
                card.set_title("Building the Shader Cache".into());
                card.set_ray_text("Ready".into());
                card.set_ray_fraction(1.0);
                card.set_path_text("3 of 9".into());
                card.set_path_fraction(0.33);
                card.set_visible(true);
                Ok(())
            },
        ),
        state(
            "Guide panel",
            Base::Startup,
            Scope::Component("GuidePanel"),
            NONE,
            |a| {
                a.ui()
                    .global::<GuideModel>()
                    .invoke_start_guide("new-design-walkthrough".into());
                Ok(())
            },
        ),
    ]
}

/// The first-run Welcome dialog (run with the first-run settings seed).
pub fn welcome_states() -> Vec<State> {
    vec![state(
        "Welcome",
        Base::Startup,
        Scope::Component("WelcomeDialog"),
        NONE,
        |_| Ok(()),
    )]
}

/// Opens the metadata editor of the selected design as its button does: the dialog's lists and
/// fields are filled from the row read for it.
pub(super) fn open_metadata_editor(a: &HarnessApp) -> Result<(), String> {
    let library = a.ui().global::<LibraryModel>();
    library.invoke_open_metadata_editor();
    reach("the metadata editor is open", WORKER, || {
        library.get_metadata_editor_open()
    })
}

/// States that want the library behind them.
pub fn library_states() -> Vec<State> {
    vec![
        state(
            "Metadata editor",
            Base::Library,
            Scope::Component("MetadataEditorDialog"),
            NONE,
            open_metadata_editor,
        ),
        state(
            "Preview batch",
            Base::Library,
            Scope::Component("PreviewBatchDialog"),
            DENY_PREVIEW_BATCH,
            |a| {
                let batch = a.ui().global::<pleochroma_cut::BatchModel>();
                batch.set_preview_confirming(true);
                batch.set_preview_offer_count(2);
                batch.set_preview_visible(true);
                Ok(())
            },
        ),
        state(
            "Tilt batch",
            Base::Library,
            Scope::Component("TiltBatchDialog"),
            DENY_TILT_BATCH,
            |a| {
                let batch = a.ui().global::<pleochroma_cut::BatchModel>();
                batch.set_tilt_confirming(true);
                batch.set_tilt_offer_count(2);
                batch.set_tilt_visible(true);
                Ok(())
            },
        ),
        state(
            "Library with a selected design",
            Base::Library,
            Scope::Window,
            DENY_FILTERS,
            |_| Ok(()),
        ),
    ]
}

/// Dialogs and overlays over a design in the editor.
pub fn design_dialog_states() -> Vec<State> {
    let mut states = design_dialog_states_first();
    states.extend(design_dialog_states_rest());
    states
}

/// The first half of [`design_dialog_states`].
fn design_dialog_states_first() -> Vec<State> {
    vec![
        state(
            "New Design dialog",
            Base::Design,
            Scope::Component("NewDesignDialog"),
            NONE,
            |a| {
                edit_tab(a);
                a.ui().global::<EditorModel>().set_new_dialog_open(true);
                Ok(())
            },
        ),
        state(
            "Retarget dialog",
            Base::Design,
            Scope::Component("RetargetDialog"),
            NONE,
            |a| {
                edit_tab(a);
                a.ui().global::<RetargetModel>().invoke_open();
                wait_retarget_checked(a)
            },
        ),
        state(
            "Gear remap",
            Base::Design,
            Scope::Component("GearRemapDialog"),
            NONE,
            |a| {
                edit_tab(a);
                a.ui().global::<EditorModel>().set_gear_remap_open(true);
                Ok(())
            },
        ),
        state(
            "Material editor",
            Base::Design,
            Scope::Component("MaterialEditorDialog"),
            NONE,
            |a| {
                edit_tab(a);
                if crate::support::material_editor::open_on_design(a.ui()) {
                    Ok(())
                } else {
                    Err("the material editor did not open".to_owned())
                }
            },
        ),
        state(
            "Performance graph",
            Base::Design,
            Scope::Component("PerformanceGraphDialog"),
            DENY_PERFORMANCE,
            |a| {
                edit_tab(a);
                a.ui().global::<TiltModel>().invoke_toggle_dialog();
                Ok(())
            },
        ),
        state(
            "Performance graph, video exporting",
            Base::Design,
            Scope::Component("PerformanceGraphDialog"),
            DENY_PERFORMANCE,
            |a| {
                edit_tab(a);
                a.ui().global::<TiltModel>().invoke_toggle_dialog();
                a.ui()
                    .global::<TiltVideoExportModel>()
                    .set_is_exporting(true);
                Ok(())
            },
        ),
        state(
            "Anchor explainer",
            Base::Design,
            Scope::Component("AnchorExplainer"),
            NONE,
            |a| {
                edit_tab(a);
                a.ui()
                    .global::<EditorModel>()
                    .set_anchor_explainer_open(true);
                Ok(())
            },
        ),
    ]
}

/// The second half of [`design_dialog_states`].
fn design_dialog_states_rest() -> Vec<State> {
    vec![
        state(
            "Edit as Text",
            Base::Design,
            Scope::Component("RawTextDialog"),
            NONE,
            |a| {
                edit_tab(a);
                a.ui().global::<RawTextModel>().invoke_open();
                Ok(())
            },
        ),
        state(
            "Angle sweep",
            Base::Design,
            Scope::Component("SweepDialog"),
            DENY_SWEEP,
            |a| {
                let run = Control::named("Run Sweep").inside_component("SweepDialog");
                to_mark(a, run, |a| {
                    edit_tab(a);
                    a.ui().global::<SweepModel>().invoke_open_dialog();
                    Ok(())
                })
            },
        ),
        state(
            "Cutting mode",
            Base::Design,
            Scope::Component("CuttingModeScreen"),
            NONE,
            |a| {
                edit_tab(a);
                open_cutting_mode(a)
            },
        ),
        state(
            "Export dialog",
            Base::Design,
            Scope::Component("ExportDialog"),
            NONE,
            |a| {
                design_tab(a);
                a.ui().global::<ExportModel>().set_is_open(true);
                Ok(())
            },
        ),
        state(
            "Export dialog, exporting",
            Base::Design,
            Scope::Component("ExportDialog"),
            NONE,
            |a| {
                design_tab(a);
                a.ui().global::<ExportModel>().set_is_open(true);
                a.ui().global::<ExportModel>().set_is_exporting(true);
                Ok(())
            },
        ),
        state(
            "Render jobs with two jobs",
            Base::Design,
            Scope::Component("RenderJobsPanel"),
            DENY_JOBS,
            jobs_with_rows,
        ),
        state(
            "Verdict popover",
            Base::Design,
            Scope::Popup("VerdictPopover"),
            NONE,
            super::states_reach::verdict_with_reasons,
        ),
        state(
            "Unsaved changes question",
            Base::Edited,
            Scope::Component("ConfirmActionDialog"),
            NONE,
            |a| {
                edit_tab(a);
                a.ui().global::<EditorModel>().set_unsaved_dialog_open(true);
                Ok(())
            },
        ),
    ]
}

/// Panels of the editor and the Design place's side panel over a design.
pub fn design_panel_states() -> Vec<State> {
    let mut states = design_panel_states_first();
    states.extend(design_panel_states_rest());
    states.extend(design_panel_states_window());
    states
}

/// The first half of [`design_panel_states`].
fn design_panel_states_first() -> Vec<State> {
    vec![
        state(
            "Inspector: Tier",
            Base::Design,
            Scope::Component("EditorInspector"),
            NONE,
            |a| {
                inspector(a, 0)?;
                // "+ Add" (reader label "Add Facet") is enabled only while a position is typed.
                let credit = driving::type_into(
                    a,
                    Control::named("Position of the Facet to Add").role(AccessibleRole::TextInput),
                    "24",
                )?;
                let added = reach("Add Facet is enabled", WORKER, || {
                    !Control::named("Add Facet")
                        .find_all(&a.main_view())
                        .is_empty()
                });
                credit.judge(added.is_ok());
                added
            },
        ),
        state(
            "Inspector: Preform",
            Base::Design,
            Scope::Component("EditorInspector"),
            NONE,
            |a| inspector(a, 1),
        ),
        state(
            "Inspector: Optimize",
            Base::Design,
            Scope::Component("EditorInspector"),
            NONE,
            |a| inspector(a, 2),
        ),
        state(
            "Inspector: Optimize ranges",
            Base::Design,
            Scope::Component("EditorInspector"),
            NONE,
            super::states_reach::optimize_ranges_custom,
        ),
        state(
            "Inspector: Optimize, Keep the Design's Look on",
            Base::Design,
            Scope::Component("EditorInspector"),
            NONE,
            super::states_reach::optimize_look_kept,
        ),
        state(
            "Inspector: Optimize, Look changed badge",
            Base::Design,
            Scope::Component("EditorInspector"),
            NONE,
            super::states_reach::optimize_look_changed_badge,
        ),
        state(
            "Inspector: History steps",
            Base::Edited,
            Scope::Component("EditorInspector"),
            NONE,
            |a| {
                inspector(a, 4)?;
                a.ui().global::<VariantsModel>().set_view(0);
                Ok(())
            },
        ),
        state(
            "Inspector: History variants",
            Base::Edited,
            Scope::Component("EditorInspector"),
            NONE,
            |a| {
                inspector(a, 4)?;
                a.ui().global::<VariantsModel>().set_view(1);
                pump(200);
                Ok(())
            },
        ),
        state(
            "Inspector: concave tier form",
            Base::Design,
            Scope::Component("EditorInspector"),
            NONE,
            |a| {
                edit_tab(a);
                a.ui().global::<EditorModel>().invoke_add_concave_tier();
                a.ui().global::<EditorModel>().set_inspector_height(2400.0);
                pump(250);
                Ok(())
            },
        ),
    ]
}
