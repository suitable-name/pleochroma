//! The two resets of the picture: Reset Camera and the Lighting tab's "Reset this tab".

use crate::gui::messages::MessageKind;
use crate::gui::render::look_angles::{LIGHT_ANGLES, POSE_ANGLES, drop_typed};
use super::resubmit_at_current_pose;
use crate::{
    MainWindow, SettingsModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{show_toast, solid_preview::preview_state::SolidPreviewState},
    settings::{
        SettingsPersister,
        model::{
            AppSettings, DEFAULT_LIGHT_PITCH_DEG, DEFAULT_LIGHT_YAW_DEG, LightingValues,
            write_lighting_into,
        },
    },
};
use pleochroma::render_setup::StonePose;
use pleochroma_solid::preview::camera::RESET_POSE;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// The camera, the main light and the map's turn as Reset Camera leaves them.
const fn reset_view(ctx: &mut RenderContext) {
    ctx.yaw = RESET_POSE.yaw;
    ctx.pitch = RESET_POSE.pitch;
    ctx.camera_roll = RESET_POSE.roll;
    ctx.camera_pan = RESET_POSE.pan;
    ctx.distance = RESET_POSE.distance;
    ctx.light_yaw = DEFAULT_LIGHT_YAW_DEG.to_radians();
    ctx.light_pitch = DEFAULT_LIGHT_PITCH_DEG.to_radians();
    // The light controls turn a loaded map, so the reset puts the map back too.
    ctx.hdr_yaw = 0.0;
    ctx.follows.hdr_follows_camera = false;
}

/// [`reset_view`] for the stored settings.
const fn store_reset_view(app: &mut AppSettings) {
    app.camera_yaw = RESET_POSE.yaw;
    app.camera_pitch = RESET_POSE.pitch;
    app.camera_roll = RESET_POSE.roll;
    app.camera_pan = RESET_POSE.pan;
    app.camera_distance = RESET_POSE.distance;
    app.light_yaw_deg = DEFAULT_LIGHT_YAW_DEG;
    app.light_pitch_deg = DEFAULT_LIGHT_PITCH_DEG;
    app.env_map_yaw_deg = 0.0;
    app.lighting_flags.env_map_follows_camera = false;
}

/// `ViewportModel.reset_camera`: Reset Camera. Puts the camera back to the shared Reset pose, the
/// main light to its default direction and the map to its own turn, in the render context, the
/// settings file and the Lighting tab's controls. The Stone Pose and the framing shift stay.
pub(super) fn setup_reset_camera_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
) {
    let render_ctx = render_ctx.clone();
    let settings_store = settings_store.clone();
    let preview_state = Arc::clone(preview_state);
    let ui_weak = ui.as_weak();
    ui.global::<ViewportModel>().on_reset_camera(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        drop_typed(&ui, &LIGHT_ANGLES);
        {
            let mut ctx = RenderContext::lock(&render_ctx);
            reset_view(&mut ctx);
            ctx.dirty = true;
            // Resubmit now, so both viewports show the reset pose at once.
            resubmit_at_current_pose(&ui, &ctx, &preview_state);
            drop(ctx);
        }
        settings_store.update(|s| store_reset_view(&mut s.settings));
        // The Lighting tab's direction sliders show the light the reset just moved.
        let settings = ui.global::<SettingsModel>();
        settings.set_light_yaw_deg(DEFAULT_LIGHT_YAW_DEG);
        settings.set_light_pitch_deg(DEFAULT_LIGHT_PITCH_DEG);
        settings.set_env_map_yaw_deg(0.0);
        settings.set_env_map_follows_camera(false);
    });
}

/// `ViewportModel.reset_lighting_tab`: the Lighting & Environment tab's "Reset this tab". Puts
/// every lighting field back to [`LightingValues::default`] -- the rig, light direction,
/// exposure, surface glare, backdrop, head shadow, Stone Shadow, Tray Reflection and the HDR
/// map (cleared: the lighting rig comes back) -- in the render context, the settings file and
/// the controls. The Stone Pose, which has its group on this tab, stands the stone as designed
/// again; the camera pose is not lighting and stays (Reset Camera keeps the Stone Pose in turn).
/// Like applying a saved lighting, it is a choice of the cutter's normal lighting, so a design's
/// own remembered lighting that was showing is let go (it stays saved).
pub(super) fn setup_reset_lighting_tab_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
) {
    let render_ctx = render_ctx.clone();
    let settings_store = settings_store.clone();
    let preview_state = Arc::clone(preview_state);
    let ui_weak = ui.as_weak();
    ui.global::<ViewportModel>().on_reset_lighting_tab(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        drop_typed(&ui, &LIGHT_ANGLES);
        drop_typed(&ui, &POSE_ANGLES);
        // A reset is the cutter's own choice of look: a job's view ends first.
        crate::gui::render_jobs::view::session::end(
            &ui,
            crate::gui::render_jobs::view::session::EndReason::LightingChosen,
        );
        let values = LightingValues::default();
        let rig = crate::gui::optics::offered_lighting::offered_from_label(&values.lighting_rig);
        {
            let mut ctx = RenderContext::lock(&render_ctx);
            crate::gui::render::lighting_presets::apply_values_to_context(&mut ctx, &values, rig);
            ctx.clear_env_map();
            crate::gui::render::stone_pose::stand_as_designed(&mut ctx);
            ctx.dirty = true;
            // The Solid raster stands the stone as designed at once.
            resubmit_at_current_pose(&ui, &ctx, &preview_state);
            drop(ctx);
        }
        settings_store.update(|s| {
            write_lighting_into(&values, &mut s.settings);
            s.settings.stone_pose = StonePose::IDENTITY.to_array();
        });
        crate::gui::render::stone_pose::push_stone_pose_to_controls(
            &ui,
            StonePose::IDENTITY,
            false,
        );
        // The newest word on the lighting is the cutter's: nothing still on its way for the
        // open design (a lookup, an HDR decode) may land over the reset.
        drop(crate::gui::render::design_lighting::normal_lighting_chosen(&ui));
        crate::gui::render::design_lighting::env_map_chosen();
        crate::gui::render_jobs::view::session::hdr_chosen(&ui, false);

        crate::gui::render::lighting_presets::push_lighting_values_to_controls(&ui, &values, rig);
        crate::gui::render::design_lighting::show_map_line(
            &ui,
            crate::gui::render::design_lighting::MapLine::Studio,
        );
        show_toast(&ui, "Lighting reset to the defaults.", MessageKind::Info);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gui::{
            render::{fit_view, map_choice::MapChoice, pose_camera::world_camera},
            solid_preview::preview_state::{PreviewFrame, PreviewSink},
        },
        settings::SettingsFile,
    };
    use pleochroma::renderer::env_map::EnvironmentMap;
    use pleochroma_cut_ui_units::on_ui_thread;
    use std::{cell::Cell, rc::Rc};

    struct NoSink;

    impl PreviewSink for NoSink {
        fn apply(&self, _: PreviewFrame) {}
    }

    /// A context whose camera, light and map are all off their reset values.
    fn moved_context() -> RenderContext {
        let mut ctx = RenderContext {
            yaw: 1.0,
            pitch: 0.7,
            camera_roll: 0.2,
            camera_pan: [0.1, -0.05],
            distance: 5.5,
            light_yaw: 1.0,
            light_pitch: 0.3,
            hdr_yaw: 1.0,
            frame_shift: 0.1,
            stone_pose: StonePose::from_array([30.0, 10.0, 5.0]),
            ..RenderContext::default()
        };
        ctx.follows.hdr_follows_camera = true;
        ctx
    }

    /// The stored settings with the same values off their reset values.
    fn moved_settings() -> AppSettings {
        let mut app = AppSettings {
            camera_yaw: 1.0,
            camera_pitch: 0.7,
            camera_roll: 0.2,
            camera_pan: [0.1, -0.05],
            camera_distance: 5.5,
            light_yaw_deg: 10.0,
            light_pitch_deg: 20.0,
            env_map_yaw_deg: 90.0,
            stone_pose: [30.0, 10.0, 5.0],
            ..AppSettings::default()
        };
        app.lighting_flags.env_map_follows_camera = true;
        app
    }

    fn assert_stored_reset(app: &AppSettings) {
        assert_eq!(app.camera_yaw.to_bits(), RESET_POSE.yaw.to_bits());
        assert_eq!(app.camera_pitch.to_bits(), RESET_POSE.pitch.to_bits());
        assert_eq!(app.camera_roll.to_bits(), RESET_POSE.roll.to_bits());
        assert_eq!(
            app.camera_pan.map(f32::to_bits),
            RESET_POSE.pan.map(f32::to_bits)
        );
        assert_eq!(app.camera_distance.to_bits(), RESET_POSE.distance.to_bits());
        assert_eq!(app.light_yaw_deg.to_bits(), 48.0_f32.to_bits());
        assert_eq!(app.light_pitch_deg.to_bits(), 72.0_f32.to_bits());
        assert_eq!(app.env_map_yaw_deg.to_bits(), 0.0_f32.to_bits());
        assert!(!app.lighting_flags.env_map_follows_camera);
        assert_eq!(
            app.stone_pose.map(f32::to_bits),
            [30.0_f32, 10.0, 5.0].map(f32::to_bits)
        );
    }

    #[test]
    fn reset_camera_restores_the_shared_pose_and_the_next_design_is_framed() {
        let mut ctx = moved_context();
        reset_view(&mut ctx);
        assert_eq!(world_camera(&ctx), RESET_POSE);
        assert!(fit_view::is_unzoomed(ctx.distance));
        assert_eq!(ctx.light_yaw.to_bits(), 48.0_f32.to_radians().to_bits());
        assert_eq!(ctx.light_pitch.to_bits(), 72.0_f32.to_radians().to_bits());
        assert_eq!(ctx.hdr_yaw.to_bits(), 0.0_f32.to_bits());
        assert!(!ctx.follows.hdr_follows_camera);
        assert_eq!(ctx.frame_shift.to_bits(), 0.1_f32.to_bits());
        assert_eq!(ctx.stone_pose, StonePose::from_array([30.0, 10.0, 5.0]));

        let mut app = moved_settings();
        store_reset_view(&mut app);
        assert_stored_reset(&app);
    }

    #[test]
    fn the_reset_button_resets_picture_settings_and_sliders() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let ui = MainWindow::new().expect("the window is built");
            let ctx = Arc::new(Mutex::new(moved_context()));
            let store = Arc::new(SettingsPersister::spawn(
                folder.path().join("settings.toml"),
                SettingsFile {
                    settings: moved_settings(),
                    ..SettingsFile::default()
                },
            ));
            let state = SolidPreviewState::new(Arc::new(NoSink));
            let settings = ui.global::<SettingsModel>();
            settings.set_light_yaw_deg(10.0);
            settings.set_light_pitch_deg(20.0);
            settings.set_env_map_yaw_deg(90.0);
            settings.set_env_map_follows_camera(true);
            setup_reset_camera_callback(&ui, &ctx, &store, &state);

            ui.global::<ViewportModel>().invoke_reset_camera();

            assert_eq!(world_camera(&RenderContext::lock(&ctx)), RESET_POSE);
            assert_stored_reset(&store.snapshot().settings);
            assert_eq!(settings.get_light_yaw_deg().to_bits(), 48.0_f32.to_bits());
            assert_eq!(settings.get_light_pitch_deg().to_bits(), 72.0_f32.to_bits());
            assert_eq!(settings.get_env_map_yaw_deg().to_bits(), 0.0_f32.to_bits());
            assert!(!settings.get_env_map_follows_camera());
        });
    }

    /// "Reset this tab" is a map choice: a map still on its way does not land over it.
    #[test]
    fn resetting_the_tab_ends_a_map_on_its_way() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let ui = MainWindow::new().expect("the window is built");
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            RenderContext::lock(&ctx).set_env_map(
                Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0])),
                "a.hdr",
            );
            let store = Arc::new(SettingsPersister::spawn(
                folder.path().join("settings.toml"),
                SettingsFile::default(),
            ));
            let state = SolidPreviewState::new(Arc::new(NoSink));
            setup_reset_lighting_tab_callback(&ui, &ctx, &store, &state);

            let choice = MapChoice::take();
            ui.global::<ViewportModel>().invoke_reset_lighting_tab();
            let landed = Rc::new(Cell::new(None));
            let sink = Rc::clone(&landed);
            choice.land(&ui, move |_, arrival| sink.set(Some(arrival)));

            assert_eq!(landed.get(), None);
            assert_eq!(RenderContext::lock(&ctx).shown_env_source(), None);
            assert_eq!(ui.get_toast_message(), "Lighting reset to the defaults.");
        });
    }
}
