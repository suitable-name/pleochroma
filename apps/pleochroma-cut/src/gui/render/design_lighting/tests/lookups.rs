//! What the session answers about the remembered normal lighting, and how the start's saved
//! map reaches the lighting that waits for it.

use super::super::{
    Arrival, Handles, MapLine, Normal, SESSION, begin_override, deferred::keep_preset, env_map_chosen,
    handles, hold_for_job_view, keep_loaded_map, keep_saved_map, release_job_view,
    restore_normal_lighting, setup_design_lighting_callbacks, show_job_env_map, show_map_line,
};
use super::{remember_normal, tent};
use crate::{
    MainWindow, MessageModel, SettingsModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        render::lighting_presets::{PresetApply, finish_apply},
        solid_preview::preview_state::{NullSink, SolidPreviewState},
        startup_settings::land_saved_hdr,
    },
    settings::{
        LightingPreset, SettingsFile, SettingsPersister,
        model::{LightingValues, PresetFlags},
        store::load_or_default,
    },
};
use pleochroma::renderer::env_map::EnvironmentMap;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

const LOADING: &str = "Loading the saved HDR map a.hdr...";
const FAILED: &str = "Could not reload the saved HDR map: no file";
const LOADED: &str = "Loaded: a.hdr (2\u{d7}2)";

fn map() -> Arc<EnvironmentMap> {
    Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]))
}

/// What a test keeps of a window whose start still decodes "a.hdr".
struct Waiting {
    folder: tempfile::TempDir,
    ctx: Arc<Mutex<RenderContext>>,
    handles: Handles,
}

/// Wires `ui` to a new context and settings file whose saved map "a.hdr" is still decoding.
fn waiting(ui: &MainWindow) -> Waiting {
    let folder = tempfile::tempdir().expect("a folder");
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let mut file = SettingsFile::default();
    "a.hdr".clone_into(&mut file.settings.env_map_path);
    let store = Arc::new(SettingsPersister::spawn(
        folder.path().join("settings.toml"),
        file,
    ));
    setup_design_lighting_callbacks(ui, &ctx, &store);
    RenderContext::lock(&ctx).begin_saved_env_reload("a.hdr");
    show_map_line(ui, MapLine::Remark(LOADING.to_owned()));
    Waiting {
        folder,
        ctx,
        handles: handles().expect("just set"),
    }
}

fn status(ui: &MainWindow) -> String {
    ui.global::<SettingsModel>()
        .get_env_map_status()
        .to_string()
}

fn pending(ctx: &Arc<Mutex<RenderContext>>) -> Option<String> {
    RenderContext::lock(ctx).env_map_pending.clone()
}

fn shown(ctx: &Arc<Mutex<RenderContext>>) -> Option<String> {
    RenderContext::lock(ctx)
        .shown_env_source()
        .map(str::to_owned)
}

fn remembered<R>(read: impl FnOnce(&Normal) -> R) -> R {
    SESSION.with(|session| read(session.normal.as_ref().expect("a normal lighting")))
}

fn awaited() -> Option<String> {
    remembered(|normal| normal.awaited_map.clone())
}

#[test]
fn the_saved_map_lands_behind_a_designs_lighting() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        crate::gui::messages::install(&ui);
        let start = waiting(&ui);
        let ctx = &start.ctx;

        begin_override(&ui, &start.handles);
        assert_eq!(status(&ui), "");
        assert_eq!(pending(ctx), None);
        assert_eq!(awaited().as_deref(), Some("a.hdr"));

        RenderContext::lock(ctx).set_env_map(map(), "design.hdr");
        show_map_line(&ui, MapLine::loaded(&map(), "design.hdr"));
        let designs = "Loaded: design.hdr (2\u{d7}2)";
        assert_eq!(status(&ui), designs);

        land_saved_hdr(&ui, ctx, "a.hdr", Ok(map()));
        assert_eq!(shown(ctx).as_deref(), Some("design.hdr"));
        assert_eq!(status(&ui), designs);
        assert_eq!(ui.global::<MessageModel>().get_text(), "", "kept silently");

        restore_normal_lighting(&ui, &start.handles);
        assert_eq!(shown(ctx).as_deref(), Some("a.hdr"));
        assert_eq!(status(&ui), LOADED);
        assert!(ui.global::<SettingsModel>().get_env_map_loaded());
        assert_eq!(pending(ctx), None);
    });
}

#[test]
fn leaving_the_design_before_the_map_lands_waits_for_it() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        for chosen_meanwhile in [false, true] {
            let start = waiting(&ui);
            let ctx = &start.ctx;
            begin_override(&ui, &start.handles);
            if chosen_meanwhile {
                RenderContext::lock(ctx).set_env_map(map(), "late.hdr");
                env_map_chosen();
            }
            restore_normal_lighting(&ui, &start.handles);
            assert_eq!(pending(ctx).as_deref(), Some("a.hdr"), "{chosen_meanwhile}");
            assert_eq!(status(&ui), LOADING, "{chosen_meanwhile}");

            land_saved_hdr(&ui, ctx, "a.hdr", Ok(map()));
            assert_eq!(shown(ctx).as_deref(), Some("a.hdr"), "{chosen_meanwhile}");
            assert_eq!(status(&ui), LOADED, "{chosen_meanwhile}");
        }
    });
}

#[test]
fn the_saved_map_goes_to_the_lighting_that_waits() {
    on_ui_thread(|| {
        remember_normal(Some("a.hdr"));
        assert!(!keep_saved_map("b.hdr", &Ok(map())));
        assert_eq!(awaited().as_deref(), Some("a.hdr"));
        assert!(remembered(|normal| normal.env_map.is_none()));

        assert!(keep_saved_map("a.hdr", &Ok(map())));
        remembered(|normal| {
            assert!(normal.env_map.is_some());
            assert_eq!(normal.env_source.as_deref(), Some("a.hdr"));
            assert_eq!(normal.map_line, MapLine::loaded(&map(), "a.hdr"));
            assert_eq!(normal.later, None);
            assert_eq!(normal.awaited_map, None);
        });
        assert!(!keep_saved_map("a.hdr", &Ok(map())));

        remember_normal(Some("a.hdr"));
        assert!(keep_saved_map("a.hdr", &Err("no file".to_owned())));
        remembered(|normal| {
            assert!(normal.env_map.is_none());
            assert_eq!(normal.map_line, MapLine::Remark(FAILED.to_owned()));
            assert_eq!(normal.awaited_map, None);
        });

        SESSION.with_mut(|session| session.normal = None);
        assert!(!keep_saved_map("a.hdr", &Ok(map())));
    });
}

#[test]
fn a_failure_behind_a_designs_lighting_is_told_and_shows_with_the_normal_lighting() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        crate::gui::messages::install(&ui);
        let start = waiting(&ui);
        let ctx = &start.ctx;
        begin_override(&ui, &start.handles);

        land_saved_hdr(&ui, ctx, "a.hdr", Err("no file".to_owned()));
        assert_eq!(ui.global::<MessageModel>().get_text(), FAILED);
        assert_eq!(status(&ui), "");

        restore_normal_lighting(&ui, &start.handles);
        assert_eq!(status(&ui), FAILED);
        assert!(!ui.global::<SettingsModel>().get_env_map_loaded());
        assert_eq!(pending(ctx), None);
    });
}

#[test]
fn a_job_view_holds_the_wait_like_a_designs_lighting() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let start = waiting(&ui);
        let ctx = &start.ctx;

        assert!(hold_for_job_view(&ui));
        assert_eq!(status(&ui), "");
        assert_eq!(pending(ctx), None);
        assert_eq!(awaited().as_deref(), Some("a.hdr"));

        show_job_env_map(&ui, &map(), "job.hdr");
        land_saved_hdr(&ui, ctx, "a.hdr", Ok(map()));
        assert_eq!(shown(ctx).as_deref(), Some("job.hdr"));

        release_job_view(&ui);
        assert_eq!(shown(ctx).as_deref(), Some("a.hdr"));
        assert_eq!(status(&ui), LOADED);

        // Without a wait the status line stays as it is.
        assert!(hold_for_job_view(&ui));
        assert_eq!(status(&ui), LOADED);
        assert_eq!(awaited(), None);
        release_job_view(&ui);

        begin_override(&ui, &start.handles);
        assert_eq!(status(&ui), LOADED);
        assert_eq!(awaited(), None);
        restore_normal_lighting(&ui, &start.handles);
        assert_eq!(pending(ctx), None);
    });
}

#[test]
fn a_choice_for_the_normal_lighting_ends_or_keeps_the_wait() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let _start = waiting(&ui);
        let chosen = map();

        remember_normal(Some("a.hdr"));
        keep_loaded_map(&ui, &chosen, "b.hdr");
        assert_eq!(awaited(), None);
        assert!(!keep_saved_map("a.hdr", &Ok(map())));

        remember_normal(Some("a.hdr"));
        keep_preset(&ui, &tent(), Some((&chosen, "c.hdr")));
        assert_eq!(awaited(), None);
        assert!(!keep_saved_map("a.hdr", &Ok(map())));

        remember_normal(Some("a.hdr"));
        keep_preset(&ui, &tent(), None);
        assert_eq!(awaited().as_deref(), Some("a.hdr"));
        assert!(keep_saved_map("a.hdr", &Ok(map())));
    });
}

const NORMAL_TURN: f32 = 37.0;
const PRESET_EXPOSURE: f32 = 1.75;

/// Starts with the saved HDR reload pending, then shows a design's own lighting.
fn design_over_saved_map(ui: &MainWindow, follows: bool) -> Waiting {
    crate::gui::messages::install(ui);
    let start = waiting(ui);
    start.handles.settings_store.update(|file| {
        file.settings.env_map_yaw_deg = NORMAL_TURN;
        file.settings.lighting_flags.env_map_follows_camera = follows;
    });
    begin_override(ui, &start.handles);
    assert_eq!(awaited().as_deref(), Some("a.hdr"));

    let design_map = map();
    {
        let mut ctx = RenderContext::lock(&start.ctx);
        ctx.set_env_map(Arc::clone(&design_map), "design.hdr");
        ctx.hdr_yaw = 81.0_f32.to_radians();
        ctx.follows.hdr_follows_camera = !follows;
    }
    show_map_line(ui, MapLine::loaded(&design_map, "design.hdr"));
    // The controls can update the in-memory settings while the design's lighting is pinned.
    start.handles.settings_store.update(|file| {
        "design.hdr".clone_into(&mut file.settings.env_map_path);
        file.settings.env_map_yaw_deg = 81.0;
        file.settings.lighting_flags.env_map_follows_camera = !follows;
    });
    start
}

fn preset_apply(start: &Waiting, path: Option<&str>, follows: bool) -> PresetApply {
    let values = LightingValues {
        exposure: PRESET_EXPOSURE,
        env_map_path: path.map(str::to_owned),
        env_map_yaw_deg: 119.0,
        env_map_follows_camera: follows,
        ..tent()
    };
    PresetApply {
        render_ctx: Arc::clone(&start.ctx),
        settings_store: Arc::clone(&start.handles.settings_store),
        mesh_bounding_radius: Arc::new(Mutex::new(1.0)),
        preview_state: SolidPreviewState::new(Arc::new(NullSink)),
        preset: LightingPreset::from_values("Saved look", &values, PresetFlags::USER),
    }
}

fn assert_stored_normal_environment(file: &SettingsFile, follows: bool) {
    let settings = &file.settings;
    assert_eq!(settings.env_map_path, "a.hdr");
    assert_eq!(settings.env_map_yaw_deg.to_bits(), NORMAL_TURN.to_bits());
    assert_eq!(settings.lighting_flags.env_map_follows_camera, follows);
    assert_eq!(settings.exposure.to_bits(), PRESET_EXPOSURE.to_bits());
}

fn assert_normal_environment_switches(ui: &MainWindow, start: &Waiting, follows: bool) {
    let (turn, camera_switch, exposure) = {
        let ctx = RenderContext::lock(&start.ctx);
        (ctx.hdr_yaw, ctx.follows.hdr_follows_camera, ctx.exposure)
    };
    assert_eq!(turn.to_bits(), NORMAL_TURN.to_radians().to_bits());
    assert_eq!(camera_switch, follows);
    assert_eq!(exposure.to_bits(), PRESET_EXPOSURE.to_bits());

    let settings = ui.global::<SettingsModel>();
    assert_eq!(settings.get_env_map_yaw_deg().to_bits(), NORMAL_TURN.to_bits());
    assert_eq!(settings.get_env_map_follows_camera(), follows);
    assert_stored_normal_environment(&start.handles.settings_store.snapshot(), follows);
}

#[test]
fn a_failed_preset_map_keeps_the_awaited_saved_map() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let start = design_over_saved_map(&ui, true);
        let apply = preset_apply(&start, Some("missing.hdr"), false);
        let failed = Err("no file".to_owned());
        finish_apply(&ui, &apply, Some(&failed), None, Arrival::Newest);

        assert_eq!(shown(&start.ctx), None);
        assert_eq!(pending(&start.ctx).as_deref(), Some("a.hdr"));
        assert_eq!(status(&ui), LOADING);
        assert!(!ui.global::<SettingsModel>().get_env_map_loaded());
        assert_normal_environment_switches(&ui, &start, true);

        land_saved_hdr(&ui, &start.ctx, "late.hdr", Ok(map()));
        assert_eq!(shown(&start.ctx), None);
        assert_eq!(pending(&start.ctx).as_deref(), Some("a.hdr"));
        land_saved_hdr(&ui, &start.ctx, "a.hdr", Ok(map()));
        assert_eq!(shown(&start.ctx).as_deref(), Some("a.hdr"));
        assert_eq!(pending(&start.ctx), None);
        assert_eq!(status(&ui), LOADED);
        assert!(ui.global::<SettingsModel>().get_env_map_loaded());
        assert_eq!(ui.global::<ViewportModel>().get_env_map_name(), "a.hdr");
        assert_normal_environment_switches(&ui, &start, true);

        start.handles.settings_store.flush();
        let on_disk = load_or_default(&start.folder.path().join("settings.toml"));
        assert_stored_normal_environment(&on_disk, true);
    });
}

#[test]
fn a_failed_preset_map_puts_the_decoded_normal_map_back() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let start = design_over_saved_map(&ui, false);
        let decoded = map();
        land_saved_hdr(&ui, &start.ctx, "a.hdr", Ok(Arc::clone(&decoded)));
        assert_eq!(shown(&start.ctx).as_deref(), Some("design.hdr"));

        let apply = preset_apply(&start, Some("missing.hdr"), true);
        let failed = Err("no file".to_owned());
        finish_apply(&ui, &apply, Some(&failed), None, Arrival::Newest);

        let same_map = RenderContext::lock(&start.ctx)
            .env_map
            .as_ref()
            .is_some_and(|shown| Arc::ptr_eq(shown, &decoded));
        assert!(same_map);
        assert_eq!(shown(&start.ctx).as_deref(), Some("a.hdr"));
        assert_eq!(pending(&start.ctx), None);
        assert_eq!(status(&ui), LOADED);
        assert!(ui.global::<SettingsModel>().get_env_map_loaded());
        assert_eq!(ui.global::<ViewportModel>().get_env_map_name(), "a.hdr");
        assert_normal_environment_switches(&ui, &start, false);
    });
}

#[test]
fn a_preset_without_a_map_drops_the_awaited_saved_map() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let start = design_over_saved_map(&ui, true);
        let apply = preset_apply(&start, None, false);
        finish_apply(&ui, &apply, None, None, Arrival::Newest);

        land_saved_hdr(&ui, &start.ctx, "a.hdr", Ok(map()));
        assert_eq!(shown(&start.ctx), None);
        assert_eq!(pending(&start.ctx), None);
        assert_eq!(status(&ui), "");
        assert!(!ui.global::<SettingsModel>().get_env_map_loaded());
        let settings = start.handles.settings_store.snapshot().settings;
        assert_eq!(settings.env_map_path, "");
        assert_eq!(settings.env_map_yaw_deg.to_bits(), 119.0_f32.to_bits());
        assert!(!settings.lighting_flags.env_map_follows_camera);
    });
}

#[test]
fn the_normal_map_is_known_only_while_another_lighting_shows() {
    use crate::{
        MainWindow,
        gui::render::design_lighting::{normal_lighting_chosen, normal_map},
    };

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        assert_eq!(normal_map(), None);
        super::remember_normal(None);
        assert_eq!(
            normal_map(),
            Some((Some("C:/hdr/studio.hdr".to_owned()), 0.0))
        );
        drop(normal_lighting_chosen(&ui));
        assert_eq!(normal_map(), None);
    });
}
