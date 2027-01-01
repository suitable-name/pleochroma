//! The settings file never takes a design's lighting.

use super::{tests::tent, *};
use crate::settings::{SettingsFile, model::AppSettings};

#[test]
fn values_written_into_the_settings_read_back_the_same() {
    let mut app = AppSettings::default();
    write_lighting_into(&tent(), &mut app);
    assert_eq!(lighting_values_from_app_settings(&app), tent());
    // No map is stored as an empty path, and reads back as none.
    write_lighting_into(
        &LightingValues {
            env_map_path: None,
            ..tent()
        },
        &mut app,
    );
    assert_eq!(app.env_map_path, "");
    assert_eq!(lighting_values_from_app_settings(&app).env_map_path, None);
}

/// While a design's lighting shows, the settings file keeps the normal lighting, even after
/// the exposure is nudged and the app flushes its settings on close.
#[test]
fn light_control_changes_while_a_designs_lighting_shows_never_reach_the_settings_file() {
    let dir = std::env::temp_dir().join(format!(
        "pleochroma-cut-design-lighting-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("a temp directory");
    let path = dir.join("settings.toml");
    let persister = SettingsPersister::spawn(path.clone(), SettingsFile::default());
    let normal = lighting_values_from_app_settings(&persister.snapshot().settings);

    // The design's lighting shows: the normal one is pinned over the file's lighting
    // fields, and the controls (still wired to the settings) write what they show.
    persister.set_disk_override(Some(disk_pin(&normal)));
    persister.update(|file| write_lighting_into(&tent(), &mut file.settings));
    persister.update(|file| file.settings.exposure = 2.5);
    assert_eq!(
        persister.snapshot().settings.exposure,
        2.5,
        "the running app still has what the controls set"
    );

    // The app closes.
    persister.flush();
    let on_disk =
        lighting_values_from_app_settings(&crate::settings::store::load_or_default(&path).settings);
    assert_eq!(on_disk, normal, "the next start finds the normal lighting");

    // The lighting ends (another design opens): the in-memory settings are the normal
    // lighting again and the pin is let go; the file follows them.
    persister.update(|file| write_lighting_into(&normal, &mut file.settings));
    persister.set_disk_override(None);
    persister.flush();
    let after =
        lighting_values_from_app_settings(&crate::settings::store::load_or_default(&path).settings);
    assert_eq!(after, normal);
    let _ = std::fs::remove_dir_all(&dir);
}
