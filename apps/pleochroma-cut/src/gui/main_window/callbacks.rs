//! The window's callback wiring: what works without a library, then the render, optics, tilt,
//! library, editor, view-mode and remote-rendering callbacks.

use super::state::SolidView;
use crate::{
    EditorModel, LibraryModel, MainWindow, SettingsModel, SolidPreviewModel, ViewportModel,
    bridge::{library::source::LibrarySource, render_thread::RenderContext},
    gui::{
        batch, commands, editor, editor_layout,
        external_links::{setup_reveal_last_saved_callback, setup_user_manual_callback},
        library,
        optics::{self, draft_session::DraftSession},
        remote::{setup_remote_rendering, setup_worker_callbacks},
        render, rough_plan,
        solid_preview::preview_state::{SolidPickState, SolidPreviewState},
        tilt,
        view_modes::EditViewMode,
    },
    settings::SettingsPersister,
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// Wires what works without a design library.
///
/// The preferences, the help, the shortcut list, the command palette and the update check.
/// Runs before the library is opened, so a blocked start has them too.
pub(super) fn setup_without_library(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    // Build features, set here because Slint has no `cfg!`. The "Local Compute" row shows
    // only in a `gpu` build, so a CPU-only build offers no choice it cannot act on.
    let settings = ui.global::<SettingsModel>();
    settings.set_gpu_build(cfg!(feature = "gpu"));
    // The "Adaptive Sampling" controls show only in an `adaptive-sampling` build.
    settings.set_adaptive_sampling_build(cfg!(feature = "adaptive-sampling"));

    let loaded = settings_store.snapshot().settings;
    // The interface mode, UI scale, contrast and handles the cutter chose.
    crate::gui::preferences::apply_loaded(ui, &loaded);
    // The side panel's Tiers width, inspector height and collapsed sections. Seeding and
    // wiring stay together, so that the first change the cutter makes is stored.
    editor_layout::apply_editor_layout_from_settings(ui, &loaded);
    editor_layout::setup_editor_layout_callbacks(ui, settings_store);

    // The Preferences dialog and the header's Simple | Advanced pill: save each choice
    // and apply it -- see `gui::preferences`.
    crate::gui::preferences::setup_preferences_callbacks(ui, settings_store);
    // The same dialog's "Adaptive Sampling in the Viewport" switch, which also drives the render.
    crate::gui::preferences::setup_adaptive_viewport_callback(ui, render_ctx, settings_store);
    // And the path cache entries (viewport switch, disk limit, Open Folder, Clear Path Cache).
    crate::gui::preferences::setup_path_cache_callbacks(ui, render_ctx, settings_store);
    // The Faceting Machine section of the Preferences dialog: seeded from the saved preference.
    render::faceting_machine_ui::setup_faceting_machine_callbacks(ui, render_ctx, settings_store);

    setup_user_manual_callback(ui);
    // Context help ("?" buttons, the planner's Help button) and the glossary dialog.
    crate::gui::help::setup_help_callbacks(ui);
    editor::shortcuts::setup_shortcuts_overlay(ui);
    // The command palette (Ctrl+K) reads the same Slint state the menus and buttons do.
    commands::setup_command_palette(ui);
    setup_reveal_last_saved_callback(ui);
    // The new-version check: the one-time question, the Preferences switch and, when it is
    // due, the automatic check on a background thread (never before the user said yes).
    crate::gui::update_check::setup_update_check(ui, settings_store);
    // The RADV shader workaround (Linux, Mesa's AMD driver): the Preferences switch, the
    // one-time question once the GPU adapter is known, and the restart both end in.
    crate::gui::radv_workaround::setup_radv_workaround(ui, settings_store);
}

/// Wires the persisted-layout, render, optics and tilt callbacks.
pub(super) fn setup_render_callbacks(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    solid: &SolidView,
    drafts: &DraftSession,
) {
    // Persists the library panel's collapsed state through the debounced settings writer.
    let settings_store_panel = settings_store.clone();
    ui.global::<LibraryModel>()
        .on_panel_collapsed_changed(move |collapsed: bool| {
            settings_store_panel
                .update(|s| s.settings.panel_flags.library_panel_collapsed = collapsed);
        });
    // Persists the two viewport flags: the gestures card shown once, and the folded figures
    // card. No tab reset touches them.
    // Each handler also writes the value back into its `in` property.
    let settings_store_gestures = settings_store.clone();
    let ui_weak_gestures = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_gestures_seen_set(move |seen: bool| {
            settings_store_gestures.update(|s| s.settings.panel_flags.gestures_seen = seen);
            if let Some(ui) = ui_weak_gestures.upgrade() {
                ui.global::<ViewportModel>().set_gestures_seen(seen);
            }
        });
    let settings_store_fold = settings_store.clone();
    let ui_weak_fold = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_figures_folded_set(move |folded: bool| {
            settings_store_fold.update(|s| s.settings.panel_flags.figures_folded = folded);
            if let Some(ui) = ui_weak_fold.upgrade() {
                ui.global::<ViewportModel>().set_figures_folded(folded);
            }
        });
    // The side panel's folded/tab state: restored now, saved on every change.
    crate::gui::parameters_dock::setup_parameters_dock(ui, settings_store);
    render::camera_lighting::setup_camera_and_lighting_callbacks(
        ui,
        render_ctx,
        settings_store,
        &solid.preview_state,
        &solid.mesh_bounding_radius,
    );
    render::camera_lighting::setup_camera_drag_callbacks(ui, render_ctx);
    render::material::setup_material_changed_callback(ui, render_ctx);
    render::quality::setup_stone_shadow_callback(ui, render_ctx, settings_store);
    render::quality::setup_tray_reflection_callback(ui, render_ctx, settings_store);
    render::quality::setup_backdrop_callback(ui, render_ctx, settings_store);
    render::quality::setup_surface_glare_callback(ui, render_ctx, settings_store);
    render::quality::setup_head_shadow_callback(ui, render_ctx, settings_store);
    render::quality::setup_material_and_quality_callbacks(ui, render_ctx, settings_store);
    render::material::setup_material_effect_override_callbacks(ui, render_ctx);
    render::parameter_constants::publish_parameter_constants(ui);
    // "Reset this tab" for the Stone and Render & Output tabs (Lighting has its own handler).
    render::reset_tab::setup_reset_tab_callback(ui, render_ctx, settings_store, drafts);
    render::env_map_callbacks::setup_environment_map_callbacks(ui, render_ctx, settings_store);
    render::lighting_presets::setup_lighting_preset_callbacks(
        ui,
        render_ctx,
        settings_store,
        &solid.mesh_bounding_radius,
        &solid.preview_state,
    );
    render::render_export::setup_render_export_callbacks(
        ui,
        render_ctx,
        settings_store,
        &solid.mesh_bounding_radius,
    );
    // The render queue: "Add to Queue" in the export and tilt video dialogs, the Jobs
    // window and the queue controller. Needs the export's mesh radius for presets.
    crate::gui::render_jobs::setup_render_jobs(
        ui,
        db,
        render_ctx,
        settings_store,
        &solid.mesh_bounding_radius,
    );
    // Editing queued jobs (Edit Render Job, Duplicate) and Copy to Materials.
    crate::gui::render_jobs::edit::setup(ui, render_ctx, settings_store);
    crate::gui::render_jobs::edit::copy::setup(ui);
    // Load Job View, Update Job from This View, and the material check set.
    crate::gui::render_jobs::view::setup(ui, render_ctx);
    crate::gui::render_jobs::view::update::setup(ui);
    crate::gui::render_jobs::check_set::setup(ui, render_ctx, settings_store);
    // The Stone tab's RI range chip and the RI chart.
    crate::gui::editor::ri_range::setup(ui, db, render_ctx, settings_store);
    crate::gui::editor::ri_chart::setup(ui);
    optics::custom_materials::setup_custom_material_callbacks(ui, render_ctx, db, drafts);
    library::clipboard::setup_copy_callbacks(ui);
    crate::gui::export_run::setup_export_run_callbacks(ui);
    // The curves tell the hover picture when the stone moves.
    let hover = tilt::tilt_hover_preview::setup_tilt_hover_preview_callback(ui, render_ctx);
    tilt::tilt_profile::setup_tilt_profile_callback(ui, render_ctx, settings_store, &hover);
}

/// Wires the library list, search, import, rename, delete, export and detail callbacks.
pub(super) fn setup_library_callbacks(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    library_source: &Arc<Mutex<LibrarySource>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
) {
    library::diagram_list::load_filter_options_and_initial_list(ui, db);
    library::diagram_list::setup_search_and_filter_callbacks(ui, db, library_source);
    // Regenerates previews and tilt curves for the filtered set.
    library::diagram_list::setup_regenerate_filtered_set_callbacks(
        ui,
        db,
        library_source,
        settings_store,
    );
    // The Library menu's whole-catalogue counterparts.
    batch::regenerate_all::setup_regenerate_all_callbacks(ui, db, library_source, settings_store);
    batch::setup_library_batch_model(ui);
    // The Library menu's "Plan Rough..." dialog.
    // The planner shares the Stone tab's color-preset memo.
    let color_presets = RenderContext::lock(render_ctx).color_presets.clone();
    rough_plan::setup_rough_plan_callbacks(ui, db, library_source, color_presets);
    library::diagram_list::setup_diagram_selection_and_export_callbacks(
        ui,
        db,
        library_source,
        render_ctx,
        preview_state,
    );
    // Tilt-performance filter rows (add/remove/clear-all) -- Rust-mediated but
    // UI-owned state.
    library::diagram_list::setup_performance_filter_callbacks(ui);
    library::local::setup_import_callback(ui, db, library_source, settings_store);
    library::local::setup_rename_callback(ui, db, library_source);
    library::local::setup_set_shape_callback(ui, db, library_source);
    library::local::setup_delete_callback(ui, db, library_source, render_ctx);
    library::local::setup_export_asc_callback(ui, db, library_source);
    library::local::setup_ignore_toggle_callback(ui, db, library_source);
    // Keeps a design out of the Rough Planner's candidates, without hiding it from the library.
    library::local::setup_planner_exclusion_toggle_callback(ui, db, library_source);
    library::local::setup_add_tag_callback(ui, db, library_source);
    library::local::setup_remove_tag_callback(ui, db, library_source);
    library::detail::setup_save_metadata_callback(ui, db, library_source);
    // The Cutting Instructions list.
    library::detail::setup_cutting_table_callbacks(ui);
}

/// Wires the editor's callbacks against the Solid viewport's shared handles.
pub(super) fn setup_editor(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    library_source: &Arc<Mutex<LibrarySource>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    solid: &SolidView,
    drafts: &DraftSession,
) {
    // Bundles the Solid-viewport handles into the value `editor::setup_editor_callbacks`
    // takes (see [`SolidPickState`]).
    let solid_pick_state = SolidPickState {
        pick: Arc::clone(&solid.pick),
        hover_text: Arc::clone(&solid.hover_text),
        facet_owners: Arc::clone(&solid.facet_owners),
        geometry: Arc::clone(&solid.geometry),
    };
    editor::setup_editor_callbacks(
        ui,
        &editor::EditorLinks {
            db,
            source: library_source,
            drafts,
        },
        render_ctx,
        &solid.preview_state,
        &solid.last_solved,
        &solid_pick_state,
    );
}

/// Persists the Solid viewport's view mode, and redraws on a mode change or a viewport
/// resize.
pub(super) fn setup_solid_view_mode_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
) {
    // Persists the mode (see `AppSettings::solid_view_mode`). It also recomputes
    // `render_ctx.suspend.tab_visible`, since the picture traces live only in the traced modes.
    // It re-requests a redraw at the new mode too, whoever owns the picture. Otherwise switching
    // to Diagram or Both would keep whatever the previous mode left, usually the "Solve to
    // preview" placeholder.
    let settings_store_solid_view_mode = settings_store.clone();
    let render_ctx_solid_view_mode = render_ctx.clone();
    let preview_state_solid_view_mode = Arc::clone(preview_state);
    let ui_weak_solid_view_mode = ui.as_weak();
    ui.global::<SolidPreviewModel>()
        .on_view_mode_changed(move |mode: i32| {
            // A plan still being solved was made at the old mode; the redraw requested below
            // carries a newer view serial, so the pipeline draws the plan at this mode.
            settings_store_solid_view_mode.update(|s| {
                s.settings.solid_view_mode =
                    u8::try_from(EditViewMode::from_raw(mode).raw()).unwrap_or_default();
            });
            if let Some(ui) = ui_weak_solid_view_mode.upgrade() {
                render::render_visibility::recompute_tab_visible(&ui, &render_ctx_solid_view_mode);
                let mut ctx = RenderContext::lock(&render_ctx_solid_view_mode);
                // Every traced mode restarts accumulation on entry. Otherwise a finished
                // accumulator leaves the render worker idle (`bridge/render_thread/mod.rs`),
                // and the switch shows stale pixels.
                if EditViewMode::from_raw(mode).is_traced() {
                    ctx.dirty = true;
                }
                render::camera_lighting::resubmit_at_current_pose(
                    &ui,
                    &ctx,
                    &preview_state_solid_view_mode,
                );
                drop(ctx);
                editor::replan_cut_for_view(&ui);
                // A preview reads "shown" in one view and "other view" in another.
                editor::stone_preview::announce(&ui);
                editor::picture_changed(&ui);
            }
        });
    // Handles the debounced `viewport_resized()` signal from `solid_viewport.slint`, the one
    // size signal for every owner of the picture. Without it, a resize would leave the image
    // scaled and the pick buffer misaligned until the next redraw. The resubmit is deferred one
    // event-loop turn, so it reads the size after Slint's layout pass.
    let render_ctx_viewport_resized = render_ctx.clone();
    let preview_state_viewport_resized = Arc::clone(preview_state);
    let ui_weak_viewport_resized = ui.as_weak();
    ui.global::<SolidPreviewModel>()
        .on_viewport_resized(move || {
            let ui_weak = ui_weak_viewport_resized.clone();
            let render_ctx = render_ctx_viewport_resized.clone();
            let preview_state = Arc::clone(&preview_state_viewport_resized);
            #[cfg(feature = "ui-harness")]
            let submitted = ui_weak.upgrade().map(|ui| {
                ui.global::<SolidPreviewModel>().get_viewport_layout_submitted()
            });
            slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                // A stone framed at load is framed again for the new size, before the redraw
                // reads the camera.
                render::fit_view::reframe_for_viewport(&ui, &render_ctx);
                let ctx = render_ctx
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                #[cfg(feature = "ui-harness")]
                let prior_view = preview_state.latest_view();
                render::camera_lighting::resubmit_after_viewport_resize(&ui, &ctx, &preview_state);
                #[cfg(feature = "ui-harness")]
                {
                    if let Some(view) =
                        preview_state.latest_view().filter(|view| Some(*view) != prior_view)
                    {
                        crate::harness_support::note_solid_resize(&ui, view);
                    }
                    if let Some(revision) = submitted {
                        ui.global::<SolidPreviewModel>().set_viewport_layout_applied(revision);
                    }
                }
            });
        });
}

/// Persists the editor's auto-solve budget.
pub(super) fn setup_auto_solve_budget_callbacks(
    ui: &MainWindow,
    settings_store: &Arc<SettingsPersister>,
) {
    // Persists the auto-solve budget (`AppSettings::editor_auto_solve_budget_ms`).
    let settings_store_auto_solve_budget = settings_store.clone();
    ui.global::<EditorModel>()
        .on_auto_solve_budget_ms_changed(move |budget_ms: i32| {
            // A budget change alone disarms a debounce the new policy forbids.
            editor::auto_solve_budget_changed(budget_ms);
            settings_store_auto_solve_budget.update(|s| {
                s.settings.editor_auto_solve_budget_ms =
                    u32::try_from(budget_ms).unwrap_or_default();
            });
        });
}

/// Wires the remote library, the remote-rendering handoff and the batch jobs.
///
/// Returns the handoff poll timer, which the caller must keep alive.
pub(super) fn setup_remote_and_batch(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    library_source: &Arc<Mutex<LibrarySource>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    drafts: &DraftSession,
) -> slint::Timer {
    library::remote::setup_library_source_callbacks(ui, db, library_source, settings_store);
    library::remote::setup_mirror_sync_callbacks(ui, db, library_source, settings_store);
    // Remote rendering: a repeating `slint::Timer` polls the camera and light pose. The caller
    // must keep the timer alive, since a dropped `Timer` stops firing. It is set up before
    // `setup_worker_callbacks`, which needs the `RemoteOrchestratorHandle` returned here.
    let (remote_rendering_timer, remote_orchestrator) =
        setup_remote_rendering(ui, render_ctx, settings_store);
    setup_worker_callbacks(ui, render_ctx, settings_store, &remote_orchestrator);
    // Preview thumbnails, decoded and cached off the UI thread, and the batch job that
    // generates them. The batch setup also starts the once-per-session scan for designs
    // without previews. The batch invalidates the thumbnail cache per saved design, so the
    // cache handle is passed on.
    let thumbnail_cache = batch::preview_cache::setup_preview_thumbnail_callback(ui, db);
    batch::preview::setup_preview_batch_callbacks(
        ui,
        db,
        library_source,
        render_ctx,
        settings_store,
        &thumbnail_cache,
        drafts,
    );
    // Tilt-curve batch. Unlike the preview batch, it is never scanned at startup, because
    // its cost per catalogue is much higher.
    batch::tilt::setup_tilt_batch_callbacks(ui, db, library_source, render_ctx, settings_store);
    batch::ri_range::setup(ui, db, library_source, render_ctx, settings_store);
    remote_rendering_timer
}

#[cfg(test)]
mod tests {
    use super::{super::state::apply_settings, *};
    use crate::{
        LayoutPart, LibrarySessionModel, ManipulateModel, PreferencesModel,
        gui::startup_settings::OwnMaterialsAtStart,
        settings::{SettingsFile, model::UiMode},
    };
    use pleochroma_cut_ui_units::{on_ui_thread, pump};

    /// A window over the stored `file`, wired as a start wires it before the library.
    fn started(
        folder: &tempfile::TempDir,
        file: SettingsFile,
    ) -> (MainWindow, Arc<Mutex<RenderContext>>, Arc<SettingsPersister>) {
        let path = folder.path().join("settings.toml");
        let store = Arc::new(SettingsPersister::spawn(path, file));
        SettingsPersister::install_for_this_thread(&store);
        let ui = MainWindow::new().expect("the window is built");
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup_without_library(&ui, &render_ctx, &store);
        (ui, render_ctx, store)
    }

    #[test]
    fn the_preferences_work_before_a_library_is_open() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let mut file = SettingsFile::default();
            file.settings.ui_mode = UiMode::Advanced;
            file.settings.ui_flags.high_contrast = true;
            file.settings.editor_dock_width = 700.0;
            file.settings.layout_flags.editor_layout_touched = true;
            let (ui, _render_ctx, store) = started(&folder, file);

            let prefs = ui.global::<PreferencesModel>();
            assert!(prefs.get_high_contrast());
            assert!(!prefs.get_simple_mode());
            let width = ui.global::<EditorModel>().get_dock_width();
            assert!((width - 700.0).abs() < f32::EPSILON, "{width}");
            let settings = ui.global::<SettingsModel>();
            assert_eq!(settings.get_gpu_build(), cfg!(feature = "gpu"));
            assert_eq!(
                settings.get_adaptive_sampling_build(),
                cfg!(feature = "adaptive-sampling")
            );

            prefs.invoke_high_contrast_changed(false);
            prefs.invoke_simple_mode_changed(true);
            let manipulate = ui.global::<ManipulateModel>();
            manipulate.set_snap_off(true);
            manipulate.invoke_snap_toggled();
            let stored = store.snapshot().settings;
            assert!(!stored.ui_flags.high_contrast);
            assert_eq!(stored.ui_mode, UiMode::Simple);
            assert!(stored.tool_flags.manipulate_snap_off);
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn a_late_library_keeps_the_small_screen_layout() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let (ui, render_ctx, store) = started(&folder, SettingsFile::default());
            let editor = ui.global::<EditorModel>();
            let height = editor.get_inspector_height();
            assert!((height - 380.0).abs() < f32::EPSILON, "{height}");
            editor.set_inspector_collapsed(true);
            editor.set_dock_width(600.0);

            apply_settings(&ui, &render_ctx, &store, &OwnMaterialsAtStart::default());

            assert!(editor.get_inspector_collapsed());
            let width = editor.get_dock_width();
            assert!((width - 600.0).abs() < f32::EPSILON, "{width}");
            crate::gui::window_local::release_all();
        });
    }

    /// A temporary library may miss a material that the real one holds.
    #[test]
    fn a_temporary_library_keeps_the_remembered_material() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let mut file = SettingsFile::default();
            file.settings.selected_material = "Gone".to_owned();
            let (ui, render_ctx, store) = started(&folder, file);
            let session = ui.global::<LibrarySessionModel>();
            let remembered = || store.snapshot().settings.selected_material;

            session.set_temporary(true);
            apply_settings(&ui, &render_ctx, &store, &OwnMaterialsAtStart::default());
            assert_eq!(remembered(), "Gone");

            session.set_temporary(false);
            apply_settings(&ui, &render_ctx, &store, &OwnMaterialsAtStart::default());
            assert_eq!(remembered(), "Diamond");
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn a_viewport_choice_made_before_the_library_reaches_the_picture() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let (ui, render_ctx, store) = started(&folder, SettingsFile::default());
            store.update(|s| s.settings.viewport_flags.path_cache_viewport = true);
            assert!(!RenderContext::lock(&render_ctx).options.path_cache_viewport);

            apply_settings(&ui, &render_ctx, &store, &OwnMaterialsAtStart::default());

            assert!(RenderContext::lock(&render_ctx).options.path_cache_viewport);
            crate::gui::window_local::release_all();
        });
    }

    /// The picture starts in the Solid view, which is not traced, while the render context's
    /// default says that it is visible.
    #[test]
    fn a_start_in_the_solid_view_traces_nothing() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let mut file = SettingsFile::default();
            file.settings.solid_view_mode = 1;
            let path = folder.path().join("settings.toml");
            let store = SettingsPersister::spawn(path, file);
            let ui = MainWindow::new().expect("the window is built");
            let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
            apply_settings(&ui, &render_ctx, &store, &OwnMaterialsAtStart::default());

            let preview = ui.global::<SolidPreviewModel>();
            let visible = || RenderContext::lock(&render_ctx).suspend.tab_visible;
            assert_eq!(preview.get_view_mode(), 0);
            assert!(visible());
            render::render_visibility::recompute_tab_visible(&ui, &render_ctx);
            assert!(!visible());
            preview.set_view_mode(1);
            render::render_visibility::recompute_tab_visible(&ui, &render_ctx);
            assert!(visible());
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn the_first_layout_change_after_a_blocked_start_is_stored() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let (ui, render_ctx, store) = started(&folder, SettingsFile::default());
            let editor = ui.global::<EditorModel>();
            editor.set_dock_width(700.0);
            pump(0);
            assert!(!store.snapshot().settings.layout_flags.editor_layout_touched);

            apply_settings(&ui, &render_ctx, &store, &OwnMaterialsAtStart::default());
            editor.set_inspector_collapsed(true);
            editor.invoke_layout_edited(LayoutPart::InspectorFold);

            let stored = store.snapshot().settings;
            assert!(stored.layout_flags.editor_layout_touched);
            assert!(stored.section_flags.editor_inspector_collapsed);
            crate::gui::window_local::release_all();
        });
    }
}
