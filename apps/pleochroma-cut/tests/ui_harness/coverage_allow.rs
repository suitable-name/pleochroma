//! The coverage gate's allow list: inventoried UI actions the harness deliberately never runs.
//!
//! Every uncovered callback or interactive element that is not listed here is a `coverage`
//! finding and fails the run; every entry that matches nothing in the inventory is a finding
//! too (stale). Keep the list short: each entry is a gap the owner reads, and its reason names
//! the code that makes the action unreachable or unsafe in a test run (network, a long GPU job).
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
        "network: update_check::start_check asks GitHub for the latest release",
    ),
    (
        "RemoteWorkerModel.test_worker_connection",
        "network: worker_callbacks connects to the typed worker address",
    ),
    (
        "RemoteWorkerModel.claim_token",
        "network: worker_callbacks enrols with the coordinator at the typed address",
    ),
    (
        "RemoteWorkerModel.start_mirror_sync",
        "network: library::remote mirrors the remote library over the wire",
    ),
    (
        "RemoteWorkerModel.save_remote",
        "network: saving an endpoint makes later renders and library probes connect to it",
    ),
    (
        "ExportModel.check_remote_availability",
        "network: render_export::wiring probes the configured remote worker on a thread",
    ),
    // The clipboard and the OS openers are not listed: under the `ui-harness` feature they
    // capture the text / target instead of starting a program (`harness_support`).
    // ---- long GPU jobs ----
    (
        "BatchModel.preview_generate_ray_confirmed",
        "long job: renders deterministic drafts for the whole imported set",
    ),
    (
        "components/preview_batch_dialog.slint|PreviewBatchDialog|\"Quick (Ray-Traced)\"",
        "long job: starts the whole imported set of deterministic drafts",
    ),
    (
        "BatchModel.preview_generate_confirmed",
        "long job: renders previews for the whole filtered set on the GPU",
    ),
    (
        "BatchModel.preview_generate_solid_confirmed",
        "long job: renders solid previews for the whole filtered set",
    ),
    (
        "BatchModel.tilt_generate_confirmed",
        "long job: renders tilt curves for the whole filtered set on the GPU",
    ),
    (
        "ExportModel.start_export",
        "long job: render_export::wiring starts a real final-picture export",
    ),
    (
        "TiltVideoExportModel.start_video_export",
        "long job: tilt::video_export renders every frame of a video",
    ),
    (
        "RenderJobsModel.start_queue",
        "long job: render_jobs::controller starts the queue worker",
    ),
    (
        "RenderJobsModel.run_next",
        "long job: render_jobs::controller renders the next queued job",
    ),
    (
        "RiBatchModel.start",
        "long job: batch::ri_range::wiring starts the RI range batch, which traces every design of the library on the render thread",
    ),
    (
        "LibraryModel.compute_missing_tilt_curves",
        "long job: renders a tilt curve for every library design that lacks one",
    ),
    // ---- Design Paths: the callbacks that start a run on a worker ----
    (
        "PathsModel.look_at_design",
        "long job: gui::editor::explore::sense_run starts the sensing of the open design on a worker thread that the window's close does not cancel, and holds the editor busy while it runs; the scenario paths_view_and_gallery drives the view through the model",
    ),
    (
        "PathsModel.explore",
        "long job: gui::editor::explore::actions::start_run starts a Paths run (minutes on every core) on a worker thread that the window's close does not cancel; the scenario paths_view_and_gallery drives the view through the model",
    ),
    (
        "PathsModel.explore_again",
        "long job: the same run as PathsModel.explore with the form unchanged",
    ),
    (
        "PathsModel.explore_again_without_meet_points",
        "long job: switches Keep Meet Points off, then starts the same run as PathsModel.explore",
    ),
    // ---- Design Paths: elements that start a run, or that no click can reach ----
    (
        "components/editor_inspector/paths_view.slint|PathsView|\"Explore Paths\"",
        "long job: the wide button calls PathsModel.explore (see above), which starts a Paths run on every core for minutes on a worker thread that the window's close does not cancel; the Paths states deny the label (states_paths::DENY_PATHS)",
    ),
    (
        "components/editor_inspector/paths_view.slint|PathsView|\"Explore Again\"",
        "long job: the button calls PathsModel.explore_again (see above), a new Paths run; the Paths states deny the label (states_paths::DENY_PATHS)",
    ),
    (
        "components/path_card.slint|PathActions|\"Explore Further\"",
        "long job: the card menu's item calls PathsModel.explore_further, which starts a Paths run from the path; the Paths states open the menu and deny the label (states_paths::DENY_PATHS)",
    ),
    (
        "components/editor_inspector/paths_view.slint|PathsView|\"HOW FAR TO LOOK\"",
        "inert: this fold head shows only while a run is active and is built with enabled: false (the section is folded to its summary for the run), so no press reaches it; the 'run in the inspector' state shows it",
    ),
    (
        "components/paths_gallery.slint|GalleryFrame|\"Dock\"",
        "no pass reaches it: the button exists only in the pop-out PathsWindow (window_mode), and the harness has no secondary-window pass for that window (harness_support has no accessor for it); the scenario paths_view_and_gallery drives PathsModel.dock through the model and PathsModel.dock has a direct-invoke row",
    ),
    // ---- elements whose click would do one of the above ----
    (
        "components/preferences_dialog.slint|PreferencesDialog|\"Check Now\"",
        "network: the button calls UpdateModel.check_now (see above); smoke denies it by label",
    ),
    (
        "components/performance_graph/tilt_video_export_section.slint|TiltVideoExportSection|\"Export Tilt Video\"",
        "long job: the button calls TiltVideoExportModel.start_video_export (see above)",
    ),
    (
        "components/export_dialog.slint|ExportDialog|\"Start Export\"",
        "long job: the button calls ExportModel.start_export (see above); the overlay passes deny it (overlay_states::OVERLAY_DENY)",
    ),
    (
        "components/render_jobs/jobs_panel.slint|RenderJobsPanel|\"Start Queue\"",
        "long job: the button calls RenderJobsModel.start_queue (see above); denied in the Render Jobs states (overlay_states::DENY_JOBS)",
    ),
    (
        "components/render_jobs/job_row_menu.slint|JobRowMenu|\"Run Next\"",
        "long job: the row menu's item calls RenderJobsModel.run_next (see above); denied in the Render Jobs states (overlay_states::DENY_JOBS) and never pressed by coverage_reach:render jobs",
    ),
    (
        "components/ri_range_batch_dialog.slint|RiRangeBatchDialog|\"Compute\"",
        "long job: the button calls RiBatchModel.start (see above), which traces every design of the library; the dialog's passes close it with Not Now or Cancel only (dialogs/job_overlays.rs)",
    ),
    (
        "components/gem_viewport/problem_banner.slint|ProblemBanner|\"Recompute\"",
        "long job: Recompute on the problem banner under the picture's toolbar calls EditorModel.solve for the open design, like the stale badge below; the banner's state denies the label (states_popups::DENY_RECOMPUTE) and EditorModel.solve has a direct-invoke row",
    ),
    (
        "components/filter_panel.slint|FilterPanel|compute_now_touch",
        "long job: the button calls LibraryModel.compute_missing_tilt_curves (see above)",
    ),
    (
        "components/tilt_batch_dialog.slint|TiltBatchDialog|\"Compute\"",
        "long job: the button calls BatchModel.tilt_generate_confirmed (see above)",
    ),
    (
        "components/preview_batch_dialog.slint|PreviewBatchDialog|\"Quick (Solid)\"",
        "long job: the button calls BatchModel.preview_generate_solid_confirmed (see above)",
    ),
    (
        "components/preferences_dialog.slint|PreferencesDialog|\"Check for New Versions\"",
        "network: switching it on calls UpdateModel.enabled_changed(true), which update_check::start_check turns into a GitHub request when a check is due",
    ),
    // ---- elements that exist only while a long job or a network exchange runs ----
    (
        "components/remote_worker_dialog.slint|RemoteWorkerDialog|tip-button-testing-connection",
        "network: the button is the Test Connection / Cancel pair of RemoteWorkerModel.test_worker_connection (allow-listed above); the pass denies it by label (overlay_states::DENY_REMOTE)",
    ),
    (
        "components/remote_worker_dialog.slint|RemoteWorkerDialog|tip-button-testing-connection-2",
        "network: second Test Connection button of the same dialog, same callback and same deny",
    ),
    (
        "components/remote_worker_dialog.slint|RemoteWorkerDialog|tip-button-mirror-in-progress",
        "network: the button calls RemoteWorkerModel.start_mirror_sync (allow-listed above); denied by the label \"mirror\"",
    ),
    (
        "components/remote_worker_dialog.slint|RemoteWorkerDialog|tip-button-claiming-token",
        "network: the button calls RemoteWorkerModel.claim_token (allow-listed above); denied by the label \"claim\"",
    ),
    (
        "components/export_chip.slint|ExportChip|chip_touch",
        "needs a running final-picture export (ExportModel.is_exporting is driven by render_export::wiring after start_export, which is allow-listed as a long job)",
    ),
    (
        "components/export_chip.slint|ExportChip|cancel_touch",
        "needs a running final-picture export (see the chip above)",
    ),
    (
        "components/editor_status_strip.slint|ActivityChip|cancel_touch",
        "needs a running background activity (a solve, search or render that the status strip lists); those are long jobs",
    ),
    (
        "components/editor_inspector/optimize_tab.slint|OptimizeTab|\"Compare...\"",
        "needs finished Optimize candidates (EditorModel.optimize_candidates is filled by a long search on the render thread); the button opens the inline Compare pane (CompareModel.open_optimize), not a window",
    ),
    (
        "components/editor_inspector/optimize_tab.slint|OptimizeTab|\"Apply This Candidate\"",
        "needs finished Optimize candidates (see above)",
    ),
    (
        "components/editor_inspector/optimize_tab.slint|OptimizeTab|preview_check",
        "needs finished Optimize candidates (see above)",
    ),
    (
        "locate_window.slint|LocateWindow|\"Solve\"",
        "needs photos loaded into the Locate window; loading them is an OS file dialog onto real image files the profile does not hold",
    ),
    (
        "locate_window.slint|LocateWindow|\"Accept\"",
        "needs a located inclusion, i.e. a solved Locate window (see Solve)",
    ),
    (
        "locate_window.slint|LocateWindow|\"Re-Open\"",
        "needs an accepted location (see Accept)",
    ),
    (
        "components/rough_planner/menus.slint|RoughMenus|\"Export\"",
        "an entry of a saved plan's \"...\" menu: needs a saved plan (planner_save_and_reopen) and smoke denies the exact label \"export\" (support/smoke.rs DEFAULT_DENY); RoughPlanModel.export_saved and the menu's action 2 (RoughPlanModel.saved_menu) are driven by planner_export_import_psrd and planner_steps_and_tabs through the callbacks",
    ),
    // ---- needs a GPU render, a long job or real files ----
    (
        "components/retarget_dialog/baseline_compare.slint|BaselineComparePanel|\"Compare Visually…\"",
        "GPU render: opens the Compare window for the snapshot, which renders both designs (the window itself is passed by window:compare:split view)",
    ),
    (
        "components/retarget_dialog/optimize_section.slint|OptimizeSection|action-button-search-done",
        "long job: RetargetModel.search runs the Optimize search over every crown and pavilion angle on a worker (the pass denies the label \"search\")",
    ),
    (
        "components/editor_inspector/variants_section.slint|VariantsSection|\"Compare Pictures\"",
        "GPU render: VariantsModel.compare_pictures opens the Compare window, which renders both chosen variants (the pass denies the label)",
    ),
    (
        "components/editor_command_bar/edit_groups.slint|SolveGroup|\"Deep Solve\"",
        "long job: Deep Solve starts the slow verified solve on a worker (deep_solve_run::begin_deep_solve_run) and is enabled only for a design with printed proportions; its callback EditorModel.deep_solve has a direct-invoke row",
    ),
    (
        "components/stale_badge.slint|StaleBadge|recompute_touch",
        "long job: Recompute starts a Deep Solve or an Optimize search (the pass denies the label \"recompute\")",
    ),
    (
        "components/performance_graph_dialog.slint|PerformanceGraphDialog|\"All\"",
        "GPU render: the axis chips are enabled only when extra_axes_ready, i.e. the tilt curve of all four axes was rendered (graph_brilliance_extra_axes)",
    ),
    (
        "components/performance_graph_dialog.slint|PerformanceGraphDialog|chip-toggle-narrow-4",
        "GPU render: an axis chip, enabled only when extra_axes_ready (see the All chip)",
    ),
    (
        "components/render_jobs/job_row.slint|JobRowCard|\"Show\"",
        "needs a finished render job with a result file (RenderJobRow.can_show): jobs finish only after a long render",
    ),
    (
        "components/settings_dialog/environment_map_section.slint|EnvironmentMapSection|\"Choose…\"",
        "real file: picks and loads an HDR file through the file dialog in one step (ViewportModel.env_map_choose; no HDR file in the profile)",
    ),
    (
        "components/solid_viewport/hint_bar.slint|ManipulateHintBar|\"Discard\"",
        "needs a provisional manipulate edit: ManipulateModel.provisional_active is set by dragging a handle on the solid mesh, which the render thread builds",
    ),
    (
        "components/solid_viewport/hint_bar.slint|ManipulateHintBar|\"Flip\"",
        "needs a provisional manipulate edit (see Discard)",
    ),
    (
        "components/solid_viewport/hint_bar.slint|ManipulateHintBar|\"Symmetric\"",
        "needs a provisional manipulate edit (see Discard)",
    ),
    (
        "components/rough_planner/rough_form.slint|InclusionSection|\"Remove\"",
        "real file: removing an inclusion needs an imported mesh with an added inclusion (OBJ, STL or PLY through the file dialog)",
    ),
    (
        "rough_colour_window.slint|RoughColourWindow|\"Prepare Photos\"",
        "long job + real files: aligns eight backlit photos picked through file dialogs (the pass denies the label)",
    ),
    (
        "rough_colour_window.slint|RoughColourWindow|\"Start Fit\"",
        "long job: traces light through the stone for every view, minutes on a GPU (the pass denies the label)",
    ),
    (
        "rough_colour_window.slint|RoughColourWindow|\"Refine Geometry\"",
        "long job: repeats the fit while moving the zone boundaries (the pass denies the label)",
    ),
    (
        "rough_colour_window.slint|RoughColourWindow|\"Fit Zone\"",
        "long job: fits a primitive to marks made on the photos (the pass denies the label)",
    ),
    (
        "rough_colour_window.slint|RoughColourWindow|\"Suggest from the Photos\"",
        "long job: looks for color boundaries in the prepared photos (the pass denies the label)",
    ),
    (
        "rough_colour_window.slint|RoughColourWindow|\"Accept\"",
        "needs a finished fit (a suggestion list, and a saved plan for the final Accept: RoughColourWindow.can_accept)",
    ),
    (
        "rough_colour_window.slint|RoughColourWindow|\"Export Report...\"",
        "real files: writes a Markdown report and the pictures to a folder (the pass denies the label)",
    ),
    (
        "rough_colour_window.slint|RoughColourWindow|\"Add Zones...\"",
        "needs a finished fit: zoned_prompt is published only after a fit whose result has no zones",
    ),
    (
        "rig_window.slint|RigWindow|\"Save Calibrated Rig\"",
        "needs a successful calibration from real cube photos (RigWindow.can_save_calibrated)",
    ),
    // ---- dialogs and panels (scenarios/coverage/states_dialogs.rs) ----
    (
        "components/preview_batch_dialog.slint|PreviewBatchDialog|tip-button-from-import-2",
        "long job: the button is \"Generate\" / \"Full Render\" and calls BatchModel.preview_generate_confirmed (allow-listed above); the pass denies the labels \"generate\" and \"full render\" (states_dialogs::DENY_IMPORT_BATCH)",
    ),
    (
        "components/sweep_dialog/sweep_form.slint|SweepForm|sweep-button-running",
        "long job: the button is \"Run Sweep\" (SweepModel.run solves the design at every angle of the range on a worker) or, while one runs, \"Cancel\"; the pass denies the label \"run sweep\" and prepares a finished three-angle sweep outside the pass (states_dialogs::sweep_with_results)",
    ),
    // ---- library row menu (scenarios/coverage/states_editor.rs) ----
    (
        "components/diagram_list.slint|DiagramListView|kebab_item1",
        "GPU render: \"Generate Previews\" calls LibraryModel.generate_previews_for_entry; denied in the states_editor row-menu states",
    ),
    (
        "components/diagram_list.slint|DiagramListView|kebab_item2",
        "GPU render: \"Compute Tilt Curves\" calls LibraryModel.compute_tilt_curves_for_entry; denied in the states_editor row-menu states",
    ),
    // ---- Color Pattern editor (scenarios/secondary_windows.rs::color_pattern_window) ----
    (
        "ColorPatternModel.*",
        "the color_pattern_window scenario opens the window on a seeded pattern and drives the view switch and swap, the Start From gallery (open, close, typical, template, preset, delete and name callbacks), the layer list (select, hide, add, rename, duplicate, move, reorder, delete), the From variant dropdown, Convert, the color picker (open, L/C/H fields, plane and hue drags, hex, variant chip, cancel, apply), undo, cancel and discard; the slider and toolbar callbacks (size, parameters, shape, axis, tilt and turn, scale mode, softness, slice position, viewport pointer) edit a pattern in a window the field-touch pass cannot reach (no state hands it focus), and their rules are unit-tested in gui/color_pattern",
    ),
    (
        "color_pattern_window.slint|*",
        "a secondary window: only the color_pattern_window scenario's sweeps reach it, the field-touch pass does not touch it",
    ),
    (
        "components/color_pattern/*",
        "parts of the Color Pattern window (see color_pattern_window.slint above)",
    ),
    // ---- Material Reference window (scenarios/material_reference.rs) ----
    (
        "components/material_reference/*",
        "the pages of the Material Reference window, a secondary window (material_reference_window.slint itself holds no control, and the kit's sort headers and table rows are sites of these files): only the material_reference_window scenario reaches it (opened from Help > Material Reference... or the Stone tab's Material Details... button), pressing its headers, chips, switch, buttons and Escape by label and sweeping both pages at the default and the minimum size; the field-touch pass does not touch it",
    ),
    (
        "MaterialReferenceModel.duplicate_as_custom",
        "opens the Material Editor in the main window on a copy of the material (the same path as Load Preset Template); the scenario leaves the button alone so no dialog stays open",
    ),
    (
        "MaterialReferenceModel.edit_material",
        "opens the Material Editor in the main window on the user's own material; the scenario leaves the button alone so no dialog stays open",
    ),
    (
        "ViewportModel.material_editor_prefill_for",
        "pushes the Material Editor's fields for a named material; only the Material Reference's Edit Material... and Duplicate as Custom... call it, just before they open the editor, so the scenario leaves it alone so no dialog stays open",
    ),
    (
        "Zoning.add_pattern",
        "opens the Color Pattern window on the selected material's pattern; the scenario opens it through harness_support::open_color_pattern_window",
    ),
    (
        "Zoning.edit_pattern",
        "opens the Color Pattern window on the selected material's pattern (see Zoning.add_pattern)",
    ),
    (
        "Zoning.remove_pattern",
        "asks, then deletes the stored pattern of the selected material from the vault",
    ),
    (
        "components/material_editor/color_pattern_section.slint|*",
        "the section's buttons open the Color Pattern window or remove the stored pattern (Zoning.add_pattern, Zoning.edit_pattern, Zoning.remove_pattern above)",
    ),
    (
        "components/parameters_panel/parts.slint|SliderRow|text-link-link-text",
        "not reachable from any UI: the link shows while SliderRow.link_text is set, and no SliderRow site sets link_text or handles link_clicked (the optional link has no user left)",
    ),
    #[cfg(not(feature = "physical-color"))]
    (
        "components/material_editor/chromophore_picker.slint|*",
        "build without the physical-color feature: physics_state::PHYSICS_COLOR_UI is false, so color_section_view never shows the physics section (and push_view hides it again after every edit); with the feature the states_dialogs physics state drives it",
    ),
    (
        "components/rough_planner/menus.slint|RoughMenus|\"From Color Zones\"",
        "disabled in every state the harness can build: it is enabled only when the open saved plan's stored rough color has a zone that runs along the crystal (a coaxial cylinder or prism, RoughPlanModel.axis_zones_possible), which only the Rough Color wizard's zone fit writes (a long job on photos of a rig), and the seeded plan of harness_support::seed_rough_color_plan has a base and a half space only; the callback it calls, RoughPlanModel.axis_from_zones, is driven by its row in rows_axis.rs (the 'no accepted color zone' answer)",
    ),
    #[cfg(not(feature = "beam"))]
    (
        "components/export_dialog/beam_tracing.slint|*",
        "build without the beam feature (beam tracing is retired): SettingsModel.beam_build is false, so the export dialog and the tilt video section never show the Beam Tracing box (main_window sets it from cfg!(feature = \"beam\")); with the feature the states_reach beam states drive it",
    ),
    #[cfg(not(feature = "beam"))]
    (
        "components/preferences_dialog.slint|PreferencesDialog|\"Beam Tracing in Still Views\"",
        "build without the beam feature: the switch is not shown (SettingsModel.beam_build); its callback PreferencesModel.beam_viewport_changed is invoked directly in rows_startup.rs",
    ),
    #[cfg(not(feature = "beam"))]
    (
        "components/preferences_dialog.slint|PreferencesDialog|\"Instant Lighting Changes With Beams\"",
        "build without the beam feature: the switch is not shown (SettingsModel.beam_build); its callback PreferencesModel.beam_instant_lighting_changed is invoked directly in rows_startup.rs",
    ),
    #[cfg(not(feature = "adaptive-sampling"))]
    (
        "components/export_dialog/adaptive_sampling.slint|*",
        "build without the adaptive-sampling feature (optional): SettingsModel.adaptive_sampling_build is false, so the export dialog and the tilt video section never show the Adaptive Sampling box (main_window sets it from cfg!(feature = \"adaptive-sampling\")); with the feature the states_reach adaptive states drive it",
    ),
    #[cfg(not(feature = "adaptive-sampling"))]
    (
        "components/preferences_dialog.slint|PreferencesDialog|\"Adaptive Sampling in the Viewport\"",
        "build without the adaptive-sampling feature: the switch is not shown (SettingsModel.adaptive_sampling_build); its callback PreferencesModel.adaptive_viewport_changed is invoked directly in rows_startup.rs",
    ),
];
