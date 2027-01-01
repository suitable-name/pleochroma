//! Saving a lighting: the suggested and the free name, the question before a replacement, what
//! is recorded and what the save says.

use super::super::{
    captured_preset, replace_question, saved_text, setup_save_lighting_callback,
    setup_suggest_lighting_name_callback, suggested_lighting_name, unique_name,
};
use crate::{
    MainWindow, SaveLightingAnswer, ViewportModel,
    bridge::render_thread::RenderContext,
    local_time::WallClock,
    settings::{SettingsFile, SettingsPersister, model::PresetFlags},
};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::{ComponentHandle, Model};
use std::sync::{Arc, Mutex};

#[test]
fn the_suggested_lighting_name_uses_the_local_date() {
    let clock = WallClock::with_offset(1_798_068_600, 3_600);
    let name = "Office – 2026-12-24";
    assert_eq!(suggested_lighting_name("Office", clock, &[]), name);
    assert_eq!(
        suggested_lighting_name("Office", clock, &[name.to_owned()]),
        "Office – 2026-12-24 (2)"
    );
}

#[test]
fn a_suggested_lighting_name_starts_with_the_title() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let folder = tempfile::tempdir().expect("a folder");
        let store = Arc::new(SettingsPersister::spawn(
            folder.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        // Startup puts the saved rig into the context; a new context starts with another one.
        let render_ctx = Arc::new(Mutex::new(RenderContext {
            lighting_preset: pleochroma::optics::raytracer::LightingPreset::LightTent,
            ..RenderContext::default()
        }));
        setup_suggest_lighting_name_callback(&ui, &render_ctx, &store);
        let name = ui
            .global::<ViewportModel>()
            .invoke_suggest_lighting_name()
            .to_string();
        let date = name
            .strip_prefix("Light Tent + Black Cards \u{2013} ")
            .unwrap_or_else(|| panic!("{name}"));
        let shape: String = date
            .chars()
            .map(|c| if c.is_ascii_digit() { '0' } else { c })
            .collect();
        assert_eq!(shape, "0000-00-00", "{name}");
        store.close_without_flushing();
    });
}

#[test]
fn a_free_name_is_offered_unchanged() {
    assert_eq!(
        unique_name("Tent - 2026-10-12".into(), &[]),
        "Tent - 2026-10-12"
    );
}

#[test]
fn a_taken_name_gets_the_next_free_number() {
    let taken = vec!["A".to_string(), "A (2)".to_string()];
    assert_eq!(unique_name("A".into(), &taken), "A (3)");
}

#[test]
fn the_question_says_what_happens_to_the_camera_pose() {
    const ASKED: &str =
        "A saved lighting called \"Shop\" exists. Replace its look with the one you see now?";
    let shop = |yaw: Option<f32>, pitch: Option<f32>| {
        let mut preset = crate::settings::model::built_in_presets().remove(0);
        preset.name = "Shop".to_owned();
        preset.camera_yaw = yaw;
        preset.camera_pitch = pitch;
        preset
    };
    let posed = shop(Some(0.6), Some(0.45));
    let flat = shop(None, None);
    let dropped = format!(
        "{ASKED} Its camera pose is dropped, because Include the camera pose is off."
    );
    let added = format!("{ASKED} The camera pose is added.");
    assert_eq!(replace_question(&flat, false), ASKED);
    assert_eq!(replace_question(&posed, false), dropped);
    assert_eq!(replace_question(&flat, true), added);
    assert_eq!(replace_question(&posed, true), ASKED);
    assert_eq!(replace_question(&shop(Some(0.6), None), false), ASKED);
}

#[test]
fn a_saved_lighting_is_confirmed_in_its_own_words() {
    for (with_pose, replaced, expected) in [
        (false, false, "Saved lighting 'Shop'"),
        (true, false, "Saved lighting 'Shop' with the camera view"),
        (false, true, "Replaced the saved lighting 'Shop'"),
        (true, true, "Replaced the saved lighting 'Shop'"),
    ] {
        assert_eq!(
            saved_text("Shop", with_pose, replaced),
            expected,
            "{with_pose} {replaced}"
        );
    }
}

#[test]
fn the_camera_pose_is_recorded_only_when_asked_for() {
    let ctx = RenderContext {
        yaw: 0.1,
        pitch: 0.2,
        camera_roll: 0.3,
        camera_pan: [0.3, 0.1],
        exposure: 1.5,
        ..RenderContext::default()
    };
    let plain = captured_preset(&ctx, "Plain", false);
    let posed = captured_preset(&ctx, "Plain", true);
    for preset in [&plain, &posed] {
        assert_eq!(preset.name, "Plain");
        assert_eq!(preset.settings_identity, None);
        assert_eq!(preset.flags, PresetFlags::USER);
        assert_eq!(preset.exposure.to_bits(), 1.5_f32.to_bits());
    }
    assert_eq!(plain.camera_yaw, None);
    assert_eq!(plain.camera_pitch, None);
    assert_eq!(plain.camera_roll, None);
    assert_eq!(plain.camera_pan, None);
    assert_eq!(plain.stone_pose, None);
    assert_eq!(posed.camera_yaw, Some(0.1));
    assert_eq!(posed.camera_pitch, Some(0.2));
    assert_eq!(posed.camera_roll, Some(0.3));
    assert_eq!(posed.camera_pan, Some([0.3, 0.1]));
    assert_eq!(posed.stone_pose, None, "the stone stands as designed");
}

fn save_answer(saved: bool, question: &str) -> SaveLightingAnswer {
    SaveLightingAnswer {
        saved,
        question: question.into(),
    }
}

/// The newest message of the window and its kind.
fn newest_message(ui: &MainWindow) -> (String, String) {
    (
        ui.get_toast_message().to_string(),
        ui.get_toast_type().to_string(),
    )
}

fn told(text: &str, kind: &str) -> (String, String) {
    (text.to_string(), kind.to_string())
}

#[test]
fn the_save_answers_with_a_question_and_stores_nothing() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        crate::gui::messages::install(&ui);
        let folder = tempfile::tempdir().expect("a folder");
        let store = Arc::new(SettingsPersister::spawn(
            folder.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup_save_lighting_callback(&ui, &render_ctx, &store);
        let save = |name: &str, with_pose: bool, replace: bool| {
            ui.global::<ViewportModel>()
                .invoke_save_lighting(name.into(), with_pose, replace)
        };
        let saved = save_answer(true, "");
        let asked = save_answer(
            false,
            "A saved lighting called \"Shop\" exists. Replace its look with the one you see now?",
        );
        let message = || newest_message(&ui);
        let exposure = |name: &str| {
            let file = store.snapshot();
            file.preset_named(name).map(|preset| preset.exposure.to_bits())
        };
        let added = told("Saved lighting 'Shop'", "success");

        assert_eq!(save("Shop", false, false), saved);
        assert_eq!(message(), added);
        let listed = ui.global::<ViewportModel>().get_lighting_presets();
        assert_eq!(listed.row_count(), 9);

        RenderContext::lock(&render_ctx).exposure = 2.0;
        for name in ["Shop", " Shop "] {
            assert_eq!(save(name, false, false), asked, "{name:?}");
            assert_eq!(message(), added, "{name:?}");
            assert_eq!(exposure("Shop"), Some(1.0_f32.to_bits()), "{name:?}");
        }

        assert_eq!(save("Shop", false, true), saved);
        assert_eq!(
            message(),
            told("Replaced the saved lighting 'Shop'", "success")
        );
        assert_eq!(exposure("Shop"), Some(2.0_f32.to_bits()));
        assert_eq!(store.snapshot().presets.len(), 9);

        assert_eq!(save("", false, false), save_answer(false, ""));
        assert_eq!(message(), told("Type a name first.", "error"));

        assert_eq!(save("View", true, false), saved);
        assert_eq!(
            message(),
            told("Saved lighting 'View' with the camera view", "success")
        );
        let file = store.snapshot();
        let view = file.preset_named("View").expect("the view is stored");
        assert!(view.camera_yaw.is_some() && view.camera_pitch.is_some());

        // The name was free: no replacement is claimed.
        assert_eq!(save("Fresh", false, true), saved);
        assert_eq!(message(), told("Saved lighting 'Fresh'", "success"));
        store.close_without_flushing();
    });
}
