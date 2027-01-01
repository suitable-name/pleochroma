//! The coverage gate's allow list: inventoried UI actions the harness deliberately never runs.
//!
//! Every uncovered callback or interactive element that is not listed here is a `coverage`
//! finding and fails the run; every entry that matches nothing in the inventory is a finding
//! too (stale). An entry that excused nothing in a run is a finding as well: something covers its
//! item, so it must go. Keep the list short: each entry is a gap the owner reads, and its reason
//! names the code that makes the action unreachable or unsafe in a test run (network, a long GPU
//! job). A reason names the code in backticks (`Model.member`, `module::item`, a constant, a
//! scenario), at least once, and a rule test checks that every such name exists.
//!
//! Keys:
//! * a callback: `Model.name` (snake case), for example `UpdateModel.check_now`;
//! * an element: the `file|Component|id` / `file|Component|"label"` key the report prints for it;
//! * a trailing `*` makes the key a prefix.
//!
//! The direct-invoke table (`scenarios/coverage/`) has NO row for a callback listed here.

/// `(key, reason)`.
pub const ALLOW: &[(&str, &str)] = &[
    // ---- network ----
    (
        "UpdateModel.check_now",
        "network: `update_check::start_check` asks GitHub for the latest release",
    ),
    (
        "RemoteWorkerModel.claim_token",
        "network: `worker_callbacks` enrols with the coordinator at the typed address",
    ),
    (
        "RemoteWorkerModel.start_mirror_sync",
        "network: `library::remote` mirrors the remote library over the wire",
    ),
    (
        "RemoteWorkerModel.save_remote",
        "network: `worker_callbacks` saves the endpoint, and later renders and library probes connect to it",
    ),
    (
        "ExportModel.check_remote_availability",
        "network: `render_export::wiring` probes the configured remote worker on a thread",
    ),
    // The clipboard and the OS openers are not listed: under the `ui-harness` feature they
    // capture the text / target instead of starting a program (`harness_support`).
    // ---- long GPU jobs ----
    (
        "BatchModel.preview_generate_ray_confirmed",
        "long job: `BatchModel.preview_generate_ray_confirmed` renders deterministic drafts for the whole imported set",
    ),
    (
        "components/preview_batch_dialog.slint|PreviewBatchDialog|\"Quick (Ray-Traced)\"",
        "long job: `BatchModel.preview_generate_ray_confirmed` starts the whole imported set of deterministic drafts",
    ),
    (
        "BatchModel.preview_generate_confirmed",
        "long job: `BatchModel.preview_generate_confirmed` renders previews for the whole filtered set on the GPU",
    ),
    (
        "BatchModel.preview_generate_solid_confirmed",
        "long job: `BatchModel.preview_generate_solid_confirmed` renders solid previews for the whole filtered set",
    ),
    (
        "BatchModel.tilt_generate_confirmed",
        "long job: `BatchModel.tilt_generate_confirmed` renders tilt curves for the whole filtered set on the GPU",
    ),
    (
        "TiltVideoExportModel.start_video_export",
        "long job: `tilt::video_export` renders every frame of a video",
    ),
    (
        "RenderJobsModel.run_next",
        "long job: `render_jobs::controller` renders the next queued job",
    ),
    (
        "RiBatchModel.start",
        "long job: `batch::ri_range::wiring` starts the RI range batch, which traces every design of the library on the render thread",
    ),
    (
        "LibraryModel.compute_missing_tilt_curves",
        "long job: `LibraryModel.compute_missing_tilt_curves` renders a tilt curve for every library design that lacks one",
    ),
    // ---- Design Paths: the callbacks that start a run on a worker ----
    (
        "PathsModel.explore_again",
        "long job: starts the same run as `PathsModel.explore`, which the scenario `paths_detail_widens_after_a_narrow_page` drives",
    ),
    (
        "PathsModel.explore_again_without_meet_points",
        "long job: switches Keep Meet Points off, then starts the same run as `PathsModel.explore`, which the scenario `paths_detail_widens_after_a_narrow_page` drives",
    ),
    // ---- Design Paths: elements that start a run, or that no click can reach ----
    (
        "components/editor_inspector/paths_view.slint|PathsView|\"Explore Again\"",
        "long job: the button calls `PathsModel.explore_again`, which starts the same run as `PathsModel.explore` (driven by the scenario `paths_detail_widens_after_a_narrow_page`); the Paths states deny the label (`states_paths::DENY_PATHS`)",
    ),
    (
        "components/path_card.slint|PathActions|\"Explore Further\"",
        "long job: the card menu's item calls `PathsModel.explore_further`, which starts a Paths run from the path; the Paths states open the menu and deny the label (`states_paths::DENY_PATHS`)",
    ),
    (
        "components/editor_inspector/paths_view.slint|PathsView|\"HOW FAR TO LOOK\"",
        "inert: this fold head shows only while a run is active (`PathsModel.running`) and is built with enabled: false (the section is folded to its summary for the run), so no press reaches it; the 'run in the inspector' state shows it",
    ),
    // ---- elements whose click would do one of the above ----
    (
        "components/preferences_dialog.slint|PreferencesDialog|\"Check Now\"",
        "network: the button calls `UpdateModel.check_now`; smoke denies it by label",
    ),
    (
        "components/export_dialog.slint|ExportDialog|\"Start Export\"",
        "long job: the button calls `ExportModel.start_export`, which the scenario `a_refused_export_start_leaves_nothing_held` drives; the overlay passes deny the label (`smoke::COMMON_DENY`)",
    ),
    (
        "components/render_jobs/job_row_menu.slint|JobRowMenu|\"Run Next\"",
        "long job: the row menu's item calls `RenderJobsModel.run_next`; denied in the Render Jobs states (`overlay_states::DENY_JOBS`) and never pressed by coverage_reach:render jobs",
    ),
    (
        "components/ri_range_batch_dialog.slint|RiRangeBatchDialog|compute",
        "long job: the button calls `RiBatchModel.start`, which traces every design of the library; the dialog's passes close it with Not Now or Cancel only (dialogs/job_overlays.rs)",
    ),
    (
        "components/filter_panel.slint|FilterPanel|compute_now_touch",
        "long job: the button calls `LibraryModel.compute_missing_tilt_curves`",
    ),
    (
        "components/tilt_batch_dialog.slint|TiltBatchDialog|\"Compute\"",
        "long job: the button calls `BatchModel.tilt_generate_confirmed`",
    ),
    (
        "components/preview_batch_dialog.slint|PreviewBatchDialog|\"Quick (Solid)\"",
        "long job: the button calls `BatchModel.preview_generate_solid_confirmed`",
    ),
    (
        "components/preferences_dialog.slint|PreferencesDialog|\"Check for New Versions\"",
        "network: switching it on calls `UpdateModel.enabled_changed` with true, which `update_check::start_check` turns into a GitHub request when a check is due",
    ),
    // ---- elements that exist only while a long job or a network exchange runs ----
    (
        "components/remote_worker_dialog.slint|RemoteWorkerDialog|tip-button-mirror-in-progress",
        "network: the button calls `RemoteWorkerModel.start_mirror_sync`; every pass denies the label \"mirror library\" (`smoke::COMMON_DENY`)",
    ),
    (
        "components/remote_worker_dialog.slint|RemoteWorkerDialog|tip-button-claiming-token",
        "network: the button calls `RemoteWorkerModel.claim_token`; every pass denies the label \"redeem\" (`smoke::COMMON_DENY`)",
    ),
    (
        "components/export_chip.slint|ExportChip|chip_touch",
        "needs a running final-picture export (`ExportModel.is_exporting` is driven by `render_export::wiring` after `ExportModel.start_export`)",
    ),
    (
        "components/export_chip.slint|ExportChip|cancel_touch",
        "needs a running final-picture export (`ExportModel.is_exporting`)",
    ),
    // ---- needs a GPU render, a long job or real files ----
    (
        "components/retarget_dialog/baseline_compare.slint|BaselineComparePanel|\"Compare Visually...\"",
        "GPU render: opens the Compare window for the snapshot, which renders both designs (the window itself is passed by the passes of `SecondaryWindow::Compare`)",
    ),
    (
        "components/retarget_dialog/optimize_section.slint|OptimizeSection|action-button-search-done",
        "long job: `RetargetModel.search` runs the Optimize search over every crown and pavilion angle on a worker (the pass denies the label \"search\")",
    ),
    (
        "components/editor_inspector/variants_section/compare_card.slint|VariantsCompareCard|\"Compare Pictures\"",
        "GPU render: `VariantsModel.compare_pictures` opens the Compare window, which renders both chosen variants (the pass denies the label)",
    ),
    (
        "components/stale_badge.slint|StaleBadge|recompute_touch",
        "long job: Recompute starts `EditorModel.deep_solve` or an Optimize search (the pass denies the label \"recompute\")",
    ),
    (
        "components/solid_viewport/hint_bar.slint|ManipulateHintBar|\"Discard\"",
        "needs a provisional manipulate edit: `ManipulateModel.provisional_active` is set by dragging a handle on the solid mesh, which the render thread builds",
    ),
    (
        "components/solid_viewport/hint_bar.slint|ManipulateHintBar|\"Flip\"",
        "needs a provisional manipulate edit (`ManipulateModel.provisional_active`)",
    ),
    (
        "components/solid_viewport/hint_bar.slint|ManipulateHintBar|\"Symmetric\"",
        "needs a provisional manipulate edit (`ManipulateModel.provisional_active`)",
    ),
    (
        "rough_colour_window/photos.slint|ColourPhotosStep|\"Prepare Photos\"",
        "long job + real files: the `RoughColourWindow` aligns eight backlit photos picked through file dialogs (the pass denies the label)",
    ),
    (
        "rough_colour_window/fit.slint|ColourFitStep|\"Start Fit\"",
        "long job: the `RoughColourWindow` traces light through the stone for every view, minutes on a GPU (the pass denies the label)",
    ),
    (
        "rough_colour_window/fit.slint|ColourFitStep|\"Refine Geometry\"",
        "long job: the `RoughColourWindow` repeats the fit while moving the zone boundaries (the pass denies the label)",
    ),
    (
        "rough_colour_window/fit.slint|ColourFitStep|\"Suggest from the Photos\"",
        "long job: the `RoughColourWindow` looks for color boundaries in the prepared photos (the pass denies the label)",
    ),
    (
        "rough_colour_window/accept.slint|ColourAcceptStep|\"Export Report...\"",
        "real files: the `RoughColourWindow` writes a Markdown report and the pictures to a folder (the pass denies the label)",
    ),
    (
        "rough_colour_window/compare.slint|ColourCompareStep|\"Add Zones...\"",
        "needs a finished fit: `set_zoned_prompt` is published only after a fit whose result has no zones",
    ),
    (
        "rig_window.slint|RigWindow|\"Save Calibrated Rig\"",
        "needs a successful calibration from real cube photos (`set_can_save_calibrated`)",
    ),
    // ---- dialogs and panels (scenarios/coverage/states_dialogs.rs) ----
    (
        "components/preview_batch_dialog.slint|PreviewBatchDialog|tip-button-from-import-2",
        "long job: the button is \"Generate\" / \"Full Render\" and calls `BatchModel.preview_generate_confirmed`; every pass denies \"full render\" and \"quick (ray-traced)\" (`smoke::COMMON_DENY`) and the batch dialog also \"generate\" (`states_dialogs::DENY_IMPORT_BATCH`)",
    ),
    // ---- library row menu (scenarios/coverage/states_editor.rs) ----
    (
        "components/diagram_list.slint|DiagramListView|previews_entry",
        "GPU render: \"Generate Previews\" calls `LibraryModel.generate_previews_for_entry`; denied in the `states_editor` row-menu states",
    ),
    (
        "components/diagram_list.slint|DiagramListView|tilt_entry",
        "GPU render: \"Compute Tilt Curves\" calls `LibraryModel.compute_tilt_curves_for_entry`; denied in the `states_editor` row-menu states",
    ),
    // ---- Color Pattern editor (scenarios/secondary_windows.rs::color_pattern_window) ----
    // One entry per reviewed callback and no wildcard, so a callback or control added to the
    // window later is a coverage finding until someone reviews it.
    (
        "ColorPatternModel.drain_inbox",
        "`ColorPatternModel.drain_inbox` is run by a worker's post that wakes the window; no control calls it",
    ),
    #[cfg(not(feature = "physical-color"))]
    (
        "components/material_editor/chromophore_picker.slint|*",
        "In a build without physical-color, `color_section_view` hides the recipe section by default. `redo_material_recipe_shortcuts` mounts it through `hold_physics_section` to exercise recipe history keys. The feature-enabled `states_dialogs` physics state drives the picker controls.",
    ),
    #[cfg(not(feature = "physical-color"))]
    (
        "components/material_editor/chromophore_picker/growth_section.slint|*",
        "In a build without physical-color, `color_section_view` hides the recipe section by default. `redo_material_recipe_shortcuts` mounts it through `hold_physics_section` to exercise recipe history keys. The feature-enabled `states_dialogs` physics state drives the picker controls.",
    ),
    #[cfg(not(feature = "physical-color"))]
    (
        "components/material_editor/chromophore_picker/elements_section.slint|*",
        "In a build without physical-color, `color_section_view` hides the recipe section by default. `redo_material_recipe_shortcuts` mounts it through `hold_physics_section` to exercise recipe history keys. The feature-enabled `states_dialogs` physics state drives the picker controls.",
    ),
    #[cfg(not(feature = "physical-color"))]
    (
        "components/material_editor/chromophore_picker/recipe_row.slint|*",
        "In a build without physical-color, `color_section_view` hides the recipe section by default. `redo_material_recipe_shortcuts` mounts it through `hold_physics_section` to exercise recipe history keys. The feature-enabled `states_dialogs` physics state drives the picker controls.",
    ),
    #[cfg(not(feature = "physical-color"))]
    (
        "components/material_editor/chromophore_picker/pick_section.slint|*",
        "In a build without physical-color, `color_section_view` hides the recipe section by default. `redo_material_recipe_shortcuts` mounts it through `hold_physics_section` to exercise recipe history keys. The feature-enabled `states_dialogs` physics state drives the picker controls.",
    ),
    (
        "components/rough_planner/axis_panel.slint|AxisPanel|\"From Color Zones\"",
        "disabled in every state the harness can build: it is enabled only when the open saved plan's stored rough color has a zone that runs along the crystal (a coaxial cylinder or prism, `RoughPlanModel.axis_zones_possible`), which only the Rough Color wizard's zone fit writes (a long job on photos of a rig), and the seeded plan of `harness_support::seed_rough_color_plan` has a base and a half space only; the callback it calls, `RoughPlanModel.axis_from_zones`, is driven by its row in rows_axis.rs (the 'no accepted color zone' answer)",
    ),
    #[cfg(not(feature = "adaptive-sampling"))]
    (
        "components/export_dialog/adaptive_sampling.slint|*",
        "build without the adaptive-sampling feature (optional): `SettingsModel.adaptive_sampling_build` is false, so the export dialog and the tilt video section never show the Adaptive Sampling box (main_window sets it from cfg!(feature = \"adaptive-sampling\")); with the feature the states_reach adaptive states drive it",
    ),
    #[cfg(not(feature = "adaptive-sampling"))]
    (
        "components/preferences_dialog.slint|PreferencesDialog|\"Adaptive Sampling in the Viewport\"",
        "build without the adaptive-sampling feature: the switch is not shown (`SettingsModel.adaptive_sampling_build`); its callback `PreferencesModel.adaptive_viewport_changed` is invoked directly in rows_startup.rs",
    ),
];
