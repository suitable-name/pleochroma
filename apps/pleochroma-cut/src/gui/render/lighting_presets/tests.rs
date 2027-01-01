use super::{
    apply::{Framed, PresetApply, framed, land_measured},
    apply_camera_pose, apply_environment, captured_preset,
};

mod captured;
mod saving;
use crate::{
    MainWindow, SettingsModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::Lost,
        render::design_lighting::Arrival,
        solid_preview::preview_state::{NullSink, SolidPreviewState},
    },
    settings::{SettingsFile, SettingsPersister, model::LightingValues},
};
use glam::Vec3;
use pleochroma::renderer::env_map::EnvironmentMap;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_solid::preview::camera::Framing;
use slint::ComponentHandle;
use std::{
    cell::Cell,
    sync::{Arc, Mutex},
};

fn loaded_map() -> Arc<EnvironmentMap> {
    Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]))
}

/// A saved lighting is addressed by its stable key, whatever order
/// the list is in and whatever its name becomes. The callbacks took a row index (then a name),
/// which names another record once the list is sorted, a name is renamed or two records share
/// one. A rename and a delete by key touch exactly the keyed record; an entry from an old
/// settings file (no stored identity) already has a key.
#[test]
fn a_saved_lighting_is_addressed_by_its_stable_key() {
    use crate::settings::SettingsFile;
    let mut file = SettingsFile::default();
    let mut user = crate::settings::model::built_in_presets().remove(0);
    user.flags.built_in = false;
    user.settings_identity = None;
    let mut other = user.clone();
    user.name = "Mine".to_owned();
    other.name = "Other".to_owned();
    file.presets = vec![other, user];
    let key = file.presets[1].key();
    file.presets.reverse();
    assert_eq!(
        file.preset_by_id(&key).expect("found after sorting").name,
        "Mine"
    );
    file.rename_preset_by_id(&key, "Renamed").expect("renamed");
    assert_eq!(
        file.preset_by_id(&key).expect("key survives a rename").name,
        "Renamed"
    );
    assert_eq!(file.presets.iter().filter(|p| p.name == "Other").count(), 1);
    assert!(file.preset_by_id("preset:none").is_none());
    file.set_preset_export_usable_by_id(&key, true)
        .expect("flag");
    assert!(file.preset_by_id(&key).expect("kept").flags.export_usable);
    file.delete_preset_by_id(&key).expect("deleted");
    assert_eq!(file.presets.len(), 1);
    assert_eq!(file.presets[0].name, "Other");
    assert!(
        file.delete_preset_by_id(&key).is_err(),
        "a second delete finds nothing"
    );
}

/// The export mark of a saved lighting is set by its id; a name or an empty id marks nothing.
#[test]
fn the_export_mark_is_set_by_id() {
    let mut file = SettingsFile::default();
    let mut warm = crate::settings::model::built_in_presets().remove(0);
    warm.flags.built_in = false;
    warm.flags.export_usable = false;
    warm.settings_identity = None;
    let mut cold = warm.clone();
    warm.name = "Warm".to_owned();
    cold.name = "Cold".to_owned();
    file.presets = vec![warm, cold];
    let id_of_cold = file.presets[1].key();
    let marked = |file: &SettingsFile| -> Vec<String> {
        file.presets
            .iter()
            .filter(|preset| preset.flags.export_usable)
            .map(|preset| preset.name.clone())
            .collect()
    };

    assert_eq!(file.set_preset_export_usable_by_id(&id_of_cold, true), Ok(()));
    assert_eq!(marked(&file), ["Cold"]);
    assert_eq!(file.set_preset_export_usable_by_id(&id_of_cold, false), Ok(()));
    assert_eq!(marked(&file), [] as [String; 0]);
    let gone = Err("That saved lighting no longer exists.".to_owned());
    for id in ["Cold", ""] {
        assert_eq!(file.set_preset_export_usable_by_id(id, true), gone, "{id:?}");
        assert!(marked(&file).is_empty(), "{id:?}");
    }
}

/// Applying and storing a view stop at the two poles and keep every angle in between
/// bit for bit, 1.48 and its neighbors included, also when done twice.
#[test]
fn a_stored_pitch_is_limited_at_the_poles_only() {
    use std::f32::consts::FRAC_PI_2;
    let stop = 1.48_f32;
    let below = f32::from_bits(stop.to_bits() - 1);
    let above = f32::from_bits(stop.to_bits() + 1);
    let preset = crate::settings::model::built_in_presets().remove(0);
    for (stored, expected) in [
        (2.0, FRAC_PI_2),
        (-2.0, -FRAC_PI_2),
        (FRAC_PI_2, FRAC_PI_2),
        (-FRAC_PI_2, -FRAC_PI_2),
        (stop, stop),
        (-stop, -stop),
        (below, below),
        (above, above),
        (-below, -below),
        (-above, -above),
    ] {
        let values = LightingValues {
            camera_yaw: Some(0.6),
            camera_pitch: Some(stored),
            ..Default::default()
        };
        let mut ctx = RenderContext::default();
        let mut file = crate::settings::SettingsFile::default();
        for _ in 0..2 {
            apply_camera_pose(&mut ctx, &values);
            super::persist_preset_values(&mut file, &values, &preset, None);
            assert_eq!(ctx.pitch.to_bits(), expected.to_bits(), "applied {stored}");
            assert_eq!(
                file.settings.camera_pitch.to_bits(),
                expected.to_bits(),
                "stored {stored}"
            );
        }
    }
}

#[test]
fn saved_camera_roll_applies_and_older_saved_views_reset_it() {
    let mut ctx = RenderContext {
        camera_roll: 0.75,
        ..Default::default()
    };
    let mut values = LightingValues {
        camera_yaw: Some(0.6),
        camera_pitch: Some(0.45),
        camera_roll: Some(std::f32::consts::FRAC_PI_2),
        ..Default::default()
    };
    apply_camera_pose(&mut ctx, &values);
    assert_eq!(ctx.camera_roll, std::f32::consts::FRAC_PI_2);
    values.camera_roll = None;
    apply_camera_pose(&mut ctx, &values);
    assert_eq!(ctx.camera_roll, 0.0);
    values.camera_yaw = None;
    ctx.camera_roll = 0.75;
    apply_camera_pose(&mut ctx, &values);
    assert_eq!(ctx.camera_roll, 0.75, "lighting-only preserves the camera");
}

#[test]
fn saved_camera_pan_applies_and_older_saved_views_centre_the_stone() {
    let mut ctx = RenderContext {
        camera_pan: [0.5, 0.5],
        ..Default::default()
    };
    let mut values = LightingValues {
        camera_yaw: Some(0.6),
        camera_pitch: Some(0.45),
        camera_pan: Some([-0.3, 0.2]),
        ..Default::default()
    };
    apply_camera_pose(&mut ctx, &values);
    assert_eq!(ctx.camera_pan, [-0.3, 0.2]);
    values.camera_pan = None;
    apply_camera_pose(&mut ctx, &values);
    assert_eq!(ctx.camera_pan, [0.0, 0.0], "an older view is centered");
    values.camera_yaw = None;
    ctx.camera_pan = [0.5, 0.5];
    apply_camera_pose(&mut ctx, &values);
    assert_eq!(
        ctx.camera_pan,
        [0.5, 0.5],
        "lighting-only preserves the camera"
    );
}

/// The applied view's pan is what the settings file reopens with; a lighting-only apply
/// leaves the file's pan alone.
#[test]
fn applying_a_saved_view_persists_its_pan() {
    let mut file = crate::settings::SettingsFile::default();
    file.settings.camera_pan = [0.5, 0.5];
    let preset = crate::settings::model::built_in_presets().remove(0);
    super::persist_preset_values(&mut file, &preset.values(), &preset, None);
    assert_eq!(file.settings.camera_pan, [0.5, 0.5]);
    let view = LightingValues {
        camera_yaw: Some(0.6),
        camera_pitch: Some(0.45),
        camera_pan: Some([-0.3, 0.2]),
        ..Default::default()
    };
    super::persist_preset_values(&mut file, &view, &preset, None);
    assert_eq!(file.settings.camera_pan, [-0.3, 0.2]);
}

/// A saved view brings its Stone Pose, a view recorded without one stands the stone as
/// designed, and a lighting-only apply keeps the current pose.
#[test]
fn saved_stone_pose_applies_and_a_view_without_one_stands_the_stone_as_designed() {
    use pleochroma::render_setup::StonePose;
    let posed = StonePose::from_array([90.0, 30.0, 10.0]);
    let mut ctx = RenderContext {
        stone_pose: posed,
        ..Default::default()
    };
    let mut values = LightingValues {
        camera_yaw: Some(0.6),
        camera_pitch: Some(0.45),
        stone_pose: Some([45.0, 10.0, 0.0]),
        ..Default::default()
    };
    apply_camera_pose(&mut ctx, &values);
    assert_eq!(ctx.stone_pose, StonePose::from_array([45.0, 10.0, 0.0]));
    values.stone_pose = None;
    apply_camera_pose(&mut ctx, &values);
    assert_eq!(ctx.stone_pose, StonePose::IDENTITY, "an older view");
    values.camera_yaw = None;
    ctx.stone_pose = posed;
    apply_camera_pose(&mut ctx, &values);
    assert_eq!(ctx.stone_pose, posed, "lighting-only keeps the pose");
}

/// The Grading tray carries a camera pose and no Stone Pose, so applying it stands a posed
/// stone as designed; a built-in mood leaves the pose alone.
#[test]
fn applying_the_grading_tray_clears_the_stone_pose_and_a_mood_keeps_it() {
    use pleochroma::render_setup::StonePose;
    let posed = StonePose::from_array([90.0, 30.0, 10.0]);
    for preset in crate::settings::model::built_in_presets() {
        let mut ctx = RenderContext {
            stone_pose: posed,
            ..Default::default()
        };
        apply_camera_pose(&mut ctx, &preset.values().sanitised());
        if preset.name == "Grading tray" {
            assert_eq!(ctx.stone_pose, StonePose::IDENTITY);
        } else {
            assert_eq!(ctx.stone_pose, posed, "{}", preset.name);
        }
    }
}

/// What the settings file reopens with: the applied view's Stone Pose, the stone as designed
/// for a view recorded without one, and a lighting-only apply leaves the file's pose alone.
#[test]
fn applying_a_saved_view_persists_its_stone_pose() {
    let mut file = crate::settings::SettingsFile::default();
    file.settings.stone_pose = [90.0, 30.0, 10.0];
    let preset = crate::settings::model::built_in_presets().remove(0);
    super::persist_preset_values(&mut file, &preset.values(), &preset, None);
    assert_eq!(file.settings.stone_pose, [90.0, 30.0, 10.0]);
    let mut view = LightingValues {
        camera_yaw: Some(0.6),
        camera_pitch: Some(0.45),
        stone_pose: Some([45.0, 10.0, 0.0]),
        ..Default::default()
    };
    super::persist_preset_values(&mut file, &view, &preset, None);
    assert_eq!(file.settings.stone_pose, [45.0, 10.0, 0.0]);
    view.stone_pose = None;
    super::persist_preset_values(&mut file, &view, &preset, None);
    assert_eq!(file.settings.stone_pose, [0.0, 0.0, 0.0]);
}

/// A saved lighting with both tray options keeps them under the Grading tray (the file
/// and the context hold the choice), the picture there has neither, and a change of the rig to
/// the light tent brings both back.
#[test]
fn a_stored_view_keeps_its_tray_choice_under_the_grading_tray() {
    use crate::bridge::export_thread::{SceneSnapshot, TrayOptions};
    use pleochroma::{optics::raytracer::LightingPreset, render_setup::Backdrop};
    use std::sync::Mutex;

    let view = LightingValues {
        stone_shadow: true,
        tray_reflection: 0.04,
        backdrop: Backdrop::White,
        ..Default::default()
    };
    let preset = crate::settings::model::built_in_presets().remove(0);
    let mut file = crate::settings::SettingsFile::default();
    super::persist_preset_values(&mut file, &view, &preset, None);
    assert!(file.settings.lighting_flags.stone_shadow);
    assert_eq!(file.settings.tray_reflection.to_bits(), 0.04_f32.to_bits());

    let mut ctx = RenderContext::default();
    super::apply_values_to_context(&mut ctx, &view, LightingPreset::IsoHemisphere);
    let ctx = Mutex::new(ctx);
    let under_the_tray = SceneSnapshot::capture(&ctx).expect("Diamond resolves");
    let chosen = TrayOptions::of(
        true,
        0.04,
        &under_the_tray.active_planes,
        &under_the_tray.tools,
    );
    assert_eq!(under_the_tray.tray, chosen);
    assert!(!under_the_tray.stone_shadow_enabled());
    assert!(!under_the_tray.tray_reflection_applies());

    ctx.lock().expect("context").lighting_preset = LightingPreset::LightTent;
    let under_the_tent = SceneSnapshot::capture(&ctx).expect("Diamond resolves");
    assert!(under_the_tent.stone_shadow_enabled());
    assert!(under_the_tent.tray_reflection_applies());
}

/// A saved lighting without a map clears the loaded map and the file
/// that went with it.
#[test]
fn a_saved_lighting_without_a_map_clears_a_loaded_map() {
    let mut ctx = RenderContext {
        env_map: Some(loaded_map()),
        ..Default::default()
    };
    ctx.env_map_source = Some("C:/hdr/old.hdr".into());
    apply_environment(&mut ctx, None, None);
    assert!(ctx.env_map.is_none(), "the rig comes back");
    assert_eq!(ctx.loaded_env_source(), None, "and no file is named");
}

/// A saved lighting with a decoded map shows it together with its file.
#[test]
fn a_saved_lighting_with_a_map_loads_it() {
    let mut ctx = RenderContext::default();
    let map = loaded_map();
    apply_environment(
        &mut ctx,
        Some(&Ok(Arc::clone(&map))),
        Some("C:/hdr/new.hdr"),
    );
    assert!(ctx.env_map.as_ref().is_some_and(|m| Arc::ptr_eq(m, &map)));
    assert_eq!(
        ctx.loaded_env_source(),
        Some("C:/hdr/new.hdr"),
        "the map and the file it came from change together"
    );
}

/// A map that cannot be reloaded keeps the map in use and its file.
#[test]
fn a_map_that_cannot_be_reloaded_leaves_the_environment_alone() {
    let current = loaded_map();
    let mut ctx = RenderContext {
        env_map: Some(Arc::clone(&current)),
        env_map_source: Some("C:/hdr/current.hdr".into()),
        ..Default::default()
    };
    apply_environment(
        &mut ctx,
        Some(&Err("missing".to_string())),
        Some("C:/hdr/gone.hdr"),
    );
    assert!(
        ctx.env_map
            .as_ref()
            .is_some_and(|m| Arc::ptr_eq(m, &current))
    );
    assert_eq!(
        ctx.loaded_env_source(),
        Some("C:/hdr/current.hdr"),
        "the path of the map in use stays, not the one that failed"
    );
    // And with no map loaded, nothing appears out of nowhere.
    let mut empty = RenderContext::default();
    apply_environment(&mut empty, Some(&Err("missing".to_string())), Some("x.hdr"));
    assert!(empty.env_map.is_none());
    assert_eq!(empty.loaded_env_source(), None);
}

/// Applying a saved lighting whose map is missing is ONE message, and it
/// is a warning that says the look was applied and the current environment kept, never a
/// failure toast with a success toast over it.
#[test]
fn a_missing_map_is_one_accurate_partial_success_message() {
    use crate::gui::messages::MessageKind;

    let missing = Err("the file is gone".to_string());
    let (text, kind) = super::apply_outcome("Dusk", Some(&missing));
    assert_eq!(kind, MessageKind::Warning);
    assert!(text.contains("Applied lighting 'Dusk'"), "{text}");
    assert!(text.contains("the file is gone"), "{text}");
    assert!(text.contains("current environment is kept"), "{text}");

    let (text, kind) = super::apply_outcome("Dusk", Some(&Ok(loaded_map())));
    assert_eq!((text.as_str(), kind), ("Applied lighting 'Dusk'", MessageKind::Info));
    assert_eq!(super::apply_outcome("Dusk", None).1, MessageKind::Info);
}

/// A map that failed to load changes no path, so the saved source and the
/// map in the viewport stay the last intentional one; a map that loaded takes its path with it.
#[test]
fn a_failed_map_leaves_the_saved_source_alone_and_a_loaded_one_takes_its_path() {
    let mut preset = crate::settings::model::built_in_presets().remove(0);
    preset.env_map_path = Some("C:/hdr/next.hdr".to_string());
    let mut file = crate::settings::SettingsFile::default();
    file.settings.env_map_path = "C:/hdr/last.hdr".to_string();
    let failed = Err("missing".to_string());
    super::persist_preset_values(&mut file, &preset.values(), &preset, Some(&failed));
    assert_eq!(file.settings.env_map_path, "C:/hdr/last.hdr");
    super::persist_preset_values(
        &mut file,
        &preset.values(),
        &preset,
        Some(&Ok(loaded_map())),
    );
    assert_eq!(file.settings.env_map_path, "C:/hdr/next.hdr");
}

/// A saved lighting brings the map's rotation and its camera switch back, and a lighting
/// without them (an older one) puts both at their defaults.
#[test]
fn a_saved_lighting_carries_the_map_rotation_into_the_context() {
    let rig = pleochroma::optics::raytracer::LightingPreset::RingLights;
    let mut ctx = RenderContext::default();
    let turned = LightingValues {
        env_map_yaw_deg: 90.0,
        env_map_follows_camera: true,
        ..Default::default()
    };
    super::apply_values_to_context(&mut ctx, &turned, rig);
    assert_eq!(ctx.hdr_yaw.to_bits(), 90.0_f32.to_radians().to_bits());
    assert!(ctx.follows.hdr_follows_camera);
    super::apply_values_to_context(&mut ctx, &LightingValues::default(), rig);
    assert_eq!(ctx.hdr_yaw.to_bits(), 0.0_f32.to_bits());
    assert!(!ctx.follows.hdr_follows_camera);
}

/// The turn belongs to the map: a lighting whose map cannot be reloaded keeps the current
/// map's turn and camera switch instead of bringing its own.
#[test]
fn a_map_that_cannot_be_reloaded_keeps_the_current_turn() {
    let rig = pleochroma::optics::raytracer::LightingPreset::RingLights;
    let mut ctx = RenderContext {
        hdr_yaw: 30.0_f32.to_radians(),
        ..Default::default()
    };
    let mut values = LightingValues {
        env_map_yaw_deg: 90.0,
        env_map_follows_camera: true,
        ..Default::default()
    };
    super::keep_current_turn(&mut values, &ctx);
    super::apply_values_to_context(&mut ctx, &values, rig);
    assert!((ctx.hdr_yaw.to_degrees() - 30.0).abs() < 1e-4);
    assert!(!ctx.follows.hdr_follows_camera);
    assert!((values.env_map_yaw_deg - 30.0).abs() < 1e-4);
    assert!(!values.env_map_follows_camera);
}

/// Lands "Presentation" with `corners` over a context as designed, and checks that its light is
/// there in any case and its pose only with the corners.
fn land_presentation(corners: Result<Vec<Vec3>, Lost>) {
    let folder = tempfile::tempdir().expect("a folder");
    let ui = MainWindow::new().expect("the window is built");
    crate::gui::messages::install(&ui);
    let preset = crate::settings::model::built_in_presets()
        .into_iter()
        .find(|preset| preset.name == "Presentation")
        .expect("the built-in Presentation");
    let apply = PresetApply {
        render_ctx: Arc::new(Mutex::new(RenderContext::default())),
        settings_store: Arc::new(SettingsPersister::spawn(
            folder.path().join("settings.toml"),
            SettingsFile::default(),
        )),
        mesh_bounding_radius: Arc::new(Mutex::new(1.0)),
        preview_state: SolidPreviewState::new(Arc::new(NullSink)),
        preset,
    };
    let posed = corners.as_ref().is_ok_and(|corners| !corners.is_empty());
    let lost = corners.is_err();

    land_measured(&ui, &apply, None, corners, Arrival::Newest);

    let (exposure, backdrop, stone_pose) = {
        let ctx = apply.render_ctx.lock().expect("the context");
        (ctx.exposure, ctx.backdrop, ctx.stone_pose)
    };
    let settings = apply.settings_store.snapshot().settings;
    assert_eq!(exposure.to_bits(), 1.4_f32.to_bits());
    assert_eq!(backdrop, pleochroma::render_setup::Backdrop::Black);
    assert_eq!(settings.exposure.to_bits(), 1.4_f32.to_bits());
    if posed {
        assert!(stone_pose.tilt_deg > 60.0);
        assert!(settings.stone_pose[0] > 60.0);
        assert!(ui.global::<SettingsModel>().get_stone_tilt_deg() > 60.0);
    } else {
        assert!(stone_pose.is_identity());
    }
    if lost {
        let message = ui.get_toast_message();
        assert_eq!(ui.get_toast_type(), "warning");
        assert!(
            message.starts_with("Product Shot could not measure the stone"),
            "{message}"
        );
        assert!(message.contains("no memory"), "{message}");
    } else {
        assert_eq!(ui.get_toast_message(), "Applied lighting 'Presentation'");
    }
}

#[test]
fn a_measured_lighting_applies_its_light_also_without_the_corners() {
    let corners = || {
        vec![
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.7),
            Vec3::new(0.0, 0.0, -0.7),
            Vec3::new(0.0, 0.5, 0.0),
            Vec3::new(0.0, -0.8, 0.0),
        ]
    };
    on_ui_thread(move || land_presentation(Ok(corners())));
    on_ui_thread(|| land_presentation(Ok(Vec::new())));
    on_ui_thread(|| land_presentation(Err(Lost::NotStarted("no memory".into()))));
}

#[test]
fn a_saved_distance_is_fitted_or_limited_never_both() {
    let fitted = Framing {
        distance: 7.0,
        shift: 0.1,
    };
    let rows = [
        ((true, None), Framed::AsIs, (0, 0)),
        ((false, None), Framed::AsIs, (0, 0)),
        ((true, Some(3.0)), Framed::Fit(fitted), (1, 0)),
        ((false, Some(3.0)), Framed::Kept(3.0), (0, 1)),
        ((false, Some(1.0)), Framed::Kept(2.0), (0, 1)),
        ((false, Some(2.0)), Framed::Kept(2.0), (0, 1)),
        ((false, Some(12.0)), Framed::Kept(10.0), (0, 1)),
    ];
    for ((built_in, distance), expected, calls) in rows {
        let fits = Cell::new(0_u32);
        let limits = Cell::new(0_u32);
        let found = framed(
            built_in,
            distance,
            || {
                fits.set(fits.get() + 1);
                fitted
            },
            || {
                limits.set(limits.get() + 1);
                (2.0, 10.0)
            },
        );
        assert_eq!(found, expected, "{built_in} {distance:?}");
        assert_eq!((fits.get(), limits.get()), calls, "{built_in} {distance:?}");
    }
}
